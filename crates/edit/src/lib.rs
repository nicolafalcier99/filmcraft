//! Timeline edit algebra.
//!
//! Every function takes a `&mut Sequence` (the engine passes a copy-on-write clone) and either
//! applies the whole edit or returns an error leaving the sequence untouched (functions validate
//! first, or work on a clone). Track items never overlap afterwards (checked in tests).
//!
//! Semantics follow Premiere Pro:
//! - **Overwrite** replaces whatever is under the new item on its track.
//! - **Insert** pushes material right on the target tracks *and every sync-locked, unlocked track*.
//! - **Lift** leaves a gap; **Extract** closes it (ripple) on targeted + sync-locked tracks.
//! - **Ripple delete** removes items and closes the gap; fails if a sync-locked track has material in
//!   the gap (it would lose sync).
//! - Trims: regular, ripple, roll, slip, slide and rate stretch, all limited by media handles and
//!   neighbouring items.
//!
//! Keyframes are stored in media time, so trims and splits never need to move them.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable))]

pub mod captions;
pub mod frame_size;
pub mod multicam;
pub mod through;
pub mod transcript;
pub mod transitions;

use std::collections::{HashMap, HashSet};

use filmcraft_project::{AudioType, Caption, CaptionTrack, ClipId, ItemId, Sequence, Track, TrackId, TrackItem, TrackKind, Transition, TransitionId};
use filmcraft_time::{FrameRate, Tick, TimeRange};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("no such track item {0:?}")]
    NoItem(ClipId),
    #[error("no such track {0:?}")]
    NoTrack(TrackId),
    #[error("track is locked")]
    Locked,
    /// Names the sync-locked track (`A2`) whose clip is in the way.
    #[error("this edit would break sync: {0} is sync-locked and has a clip in the way (turn off its sync lock, or lock the track, to make this edit)")]
    SyncLockConflict(String),
    /// Names every clip a Ripple Delete would move onto another one, with its track.
    #[error("Ripple Delete would put clips on top of each other: {0} (move or trim one of them, or turn off that track's Sync Lock)")]
    RippleBlocked(String),
    #[error("not enough media (handles) for this trim")]
    NoHandles,
    #[error("edit would make a clip shorter than one frame")]
    TooShort,
    #[error("nothing to do")]
    Nothing,
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, EditError>;

/// Supplies fresh ids and media durations to edits.
pub struct EditCtx<'a> {
    pub next_id: &'a mut u64,
    /// Media duration of a project item (None = unlimited, e.g. stills / adjustment layers): the
    /// latest media time its clips may show.
    pub media_duration: &'a dyn Fn(ItemId) -> Option<Tick>,
    /// The earliest media time clips of a project item may show (a subclip that restricts trims
    /// starts at its In point; everything else at 0).
    pub media_start: &'a dyn Fn(ItemId) -> Tick,
    /// Minimum item duration (one sequence frame).
    pub min_duration: Tick,
}

impl EditCtx<'_> {
    pub fn alloc(&mut self) -> u64 {
        let v = *self.next_id;
        *self.next_id += 1;
        v
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    In,
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrimMode {
    Regular,
    Ripple,
    /// A regular trim that goes past the clip beside it, which gives up what the edge covers. A clip covered whole goes,
    /// and so does one that would keep less than a frame, which no later trim could work on.
    Overwrite,
    /// No other clip moves, and the end of the clip that is not dragged stays where it is. The In edge takes media away
    /// at the head and the clip's end moves instead, so the gap opens after it; the Out edge takes media away at the
    /// tail and the clip's start moves instead, so the gap opens before it. Dragged outward, the clip grows from the
    /// other end, up to the clip beside it.
    InPlace,
}

// ---------------------------------------------------------------------------------------------
// Track-level primitives
// ---------------------------------------------------------------------------------------------

/// Split the item strictly containing `t` into two. Returns the new (right) item's id.
/// `links` maps old link groups to the new group for right-hand pieces (so linked partners split
/// in the same operation stay linked to each other).
pub fn split_track_at(track: &mut Track, t: Tick, ctx: &mut EditCtx, links: &mut HashMap<u64, u64>) -> Option<ClipId> {
    let (old_id, new_id) = split_track_item(track, t, ctx, links)?;
    // transitions: those after the cut that referenced the left piece now reference the right one;
    // a transition spanning the cut on this clip's interior is removed.
    track
        .transitions
        .retain(|tr| !(tr.start < t && t < tr.end() && (tr.from == Some(old_id) || tr.to == Some(old_id)) && !(tr.from.is_some() && tr.to.is_some())));
    for tr in &mut track.transitions {
        if tr.start >= t && tr.from == Some(old_id) {
            tr.from = Some(new_id);
        }
    }
    Some(new_id)
}

/// Split the clip and its link group. The caller places any transitions on the resulting edges.
fn split_track_item(track: &mut Track, t: Tick, ctx: &mut EditCtx, links: &mut HashMap<u64, u64>) -> Option<(ClipId, ClipId)> {
    let idx = track.items.iter().position(|i| i.start < t && t < i.end())?;
    let left = &mut track.items[idx];
    let mut right = left.clone();
    let cut = t - left.start;
    left.duration = cut;
    let new_id = ClipId(ctx.alloc());
    right.id = new_id;
    right.start = t;
    right.duration -= cut;
    // a frame hold advances too: its picture is the held frame, but its effects animate from
    // `source_in` (Hold Filters off), so the right piece continues the animation. With Hold Filters
    // on it is a still, and a graphic reads its layers relative to `source_in`: that stays.
    if !right.reverse {
        if !(right.frame_hold.is_some() && right.hold_filters) {
            right.source_in += Tick((cut.0 as f64 * right.speed.abs()).round() as i64);
        }
    } else {
        // reversed: the left piece now shows the later media; keep content continuous
        let left_ref = &mut track.items[idx];
        let consumed = Tick((cut.0 as f64 * left_ref.speed.abs()).round() as i64);
        let total_src = Tick(((cut + right.duration).0 as f64 * left_ref.speed.abs()).round() as i64);
        right.source_in = left_ref.source_in;
        left_ref.source_in += total_src - consumed;
    }
    if let Some(l) = right.link {
        let nl = *links.entry(l).or_insert_with(|| ctx.alloc());
        right.link = Some(nl);
    }
    let old_id = track.items[idx].id;
    track.items.insert(idx + 1, right);
    Some((old_id, new_id))
}

/// Remove all material in `range` on a track (splitting items at the boundaries).
pub fn clear_track_range(track: &mut Track, range: TimeRange, ctx: &mut EditCtx, links: &mut HashMap<u64, u64>) -> Vec<ClipId> {
    if range.is_empty() {
        return Vec::new();
    }
    split_track_at(track, range.start, ctx, links);
    split_track_at(track, range.end(), ctx, links);
    let mut removed = Vec::new();
    track.items.retain(|i| {
        let inside = i.start >= range.start && i.end() <= range.end();
        if inside {
            removed.push(i.id);
        }
        !inside
    });
    remove_orphan_transitions(track);
    removed
}

/// Shift every item starting at or after `at` by `delta`.
pub fn shift_track_from(track: &mut Track, at: Tick, delta: Tick) {
    for i in &mut track.items {
        if i.start >= at {
            i.start += delta;
        }
    }
    for tr in &mut track.transitions {
        if tr.start >= at || (tr.end() > at && tr.from.is_none()) {
            tr.start += delta;
        }
    }
    track.sort();
}

/// Open a gap of `dur` at `at` (splitting an item that spans `at`).
pub fn insert_track_gap(track: &mut Track, at: Tick, dur: Tick, ctx: &mut EditCtx, links: &mut HashMap<u64, u64>) {
    split_track_at(track, at, ctx, links);
    shift_track_from(track, at, dur);
}

/// Whether `range` holds no items on a track.
pub fn track_range_empty(track: &Track, range: TimeRange) -> bool {
    !track.items.iter().any(|i| i.range().overlaps(&range))
}

/// Drop transitions whose clips no longer exist or are no longer adjacent to them (a transition
/// between two clips must sit on their cut: the outgoing clip's end = the incoming clip's start).
/// A one-sided fade needs only its clip. `Session::edit` runs this on every sequence an edit
/// changed, so commands need not call it themselves.
pub fn remove_orphan_transitions(track: &mut Track) {
    let ids: HashMap<ClipId, TimeRange> = track.items.iter().map(|i| (i.id, i.range())).collect();
    track.transitions.retain(|tr| !orphan(tr, |c| ids.get(&c).copied()));
}

/// Whether a transition has lost a clip or its cut; `at` is where a clip of its track is.
fn orphan(tr: &Transition, at: impl Fn(ClipId) -> Option<TimeRange>) -> bool {
    match (tr.from, tr.to) {
        (Some(f), Some(t)) => !matches!((at(f), at(t)), (Some(f), Some(t)) if f.end() == t.start),
        (Some(c), None) | (None, Some(c)) => at(c).is_none(),
        (None, None) => true,
    }
}

/// Where a transition sits: the incoming clip's start, or the outgoing clip's end for a fade to nothing.
fn transition_anchor(track: &Track, tr: &Transition) -> Option<Tick> {
    match (tr.from, tr.to) {
        (_, Some(to)) => track.item(to).map(|i| i.start),
        (Some(from), None) => track.item(from).map(|i| i.end()),
        (None, None) => None,
    }
}

/// What a transition stood on before an edit: the length of the clip a fade is on, and its anchor ([`transition_anchor`]).
#[derive(Clone, Copy)]
struct Footing {
    faded: Option<Tick>,
    anchor: Option<Tick>,
}

impl Footing {
    fn of(track: &Track, tr: &Transition) -> Self {
        Footing { faded: fade_clip(tr).and_then(|c| track.item(c)).map(|i| i.duration), anchor: transition_anchor(track, tr) }
    }
}

/// Keep transitions on their edit points after an edit moved cuts (ripple trim, roll, slide, ripple
/// speed change). Fades on resized clips are placed on the new edge. Other transitions shift
/// with their anchor, and a transition between two clips also stays within them ([`keep_within_clips`]).
fn transitions_follow_cuts(before: &Sequence, after: &mut Sequence) {
    let frame = after.settings.frame_rate.frame_duration();
    for track in after.all_tracks_mut() {
        let Some(old) = before.track(track.id) else { continue };
        follow_cuts(track, |tr| Some(Footing::of(old, tr)), frame);
    }
}

/// [`transitions_follow_cuts`] for the transitions of `track` that `before` knows.
fn follow_cuts(track: &mut Track, before: impl Fn(&Transition) -> Option<Footing>, frame: Tick) {
    let shifts: Vec<_> = track
        .transitions
        .iter()
        .map(|tr| {
            let old = before(tr)?;
            if let Some(clip) = fade_clip(tr)
                && let (Some(prior), Some(edge)) = (old.faded, fade_edge(track, clip))
                && prior != edge.range.duration
            {
                return Some((Tick::ZERO, None, Some(edge)));
            }
            let d = match (old.anchor, transition_anchor(track, tr)) {
                (Some(a), Some(b)) => b - a,
                _ => Tick::ZERO,
            };
            Some((d, clips_span(track, tr), None))
        })
        .collect();
    for (tr, shift) in track.transitions.iter_mut().zip(shifts) {
        let Some((d, within, fade_edge)) = shift else { continue };
        if let Some(edge) = fade_edge {
            // Speed/Duration may already have fitted this fade. Use the final edge once.
            place_edge_fade(tr, &edge);
            continue;
        }
        tr.start += d;
        if let Some(span) = within {
            keep_within_clips(tr, span, frame);
        }
    }
}

/// The two clips of a transition between clips as (first clip's start, cut, second clip's end),
/// while they still overlap the cut's span.
fn clips_span(track: &Track, tr: &Transition) -> Option<(Tick, Tick, Tick)> {
    match (tr.from.and_then(|c| track.item(c)), tr.to.and_then(|c| track.item(c))) {
        (Some(f), Some(t)) if f.start < t.end() => Some((f.start, t.start, t.end())),
        _ => None,
    }
}

/// Move a transition that reaches past its two clips (`span`, from [`clips_span`]) back inside
/// them, shortened when the clips are now shorter than it. Its stored alignment follows where that
/// leaves it on the cut, as `transitions::set_span` stores it (interchange): Custom Start has no
/// variant.
fn keep_within_clips(tr: &mut Transition, (lo, cut, hi): (Tick, Tick, Tick), frame: Tick) {
    if tr.start >= lo && tr.end() <= hi {
        return;
    }
    tr.duration = tr.duration.min(hi - lo);
    tr.start = tr.start.clamp(lo, hi - tr.duration);
    tr.align = transitions::stored_alignment(tr, cut, frame);
}

fn fade_clip(tr: &Transition) -> Option<ClipId> {
    match (tr.from, tr.to) {
        (None, Some(clip)) | (Some(clip), None) => Some(clip),
        _ => None,
    }
}

struct FadeEdge {
    range: TimeRange,
    keep_duration: bool,
}

fn fade_edge(track: &Track, clip: ClipId) -> Option<FadeEdge> {
    let item = track.item(clip)?;
    // Track::multicam_fade_span bounds the rendered audio even when a break
    // leaves only the anchor piece. Keep the requested duration so it can regrow.
    Some(FadeEdge { range: item.range(), keep_duration: track.kind == TrackKind::Audio && item.multicam.is_some() })
}

fn place_edge_fade(tr: &mut Transition, edge: &FadeEdge) {
    if !edge.keep_duration {
        tr.duration = tr.duration.min(edge.range.duration);
    }
    tr.start = if tr.from.is_none() { edge.range.start } else { edge.range.end() - tr.duration };
}

/// Keep a clip's one-sided transitions (a fade in from nothing, a fade out to nothing) on its edges
/// after a regular trim moved them (#374). Ordinary fades fit within the clip. Transitions between
/// two clips are left alone: a regular trim cannot move their cut.
fn fades_follow_edges(track: &mut Track, clip: ClipId) {
    let Some(edge) = fade_edge(track, clip) else { return };
    for tr in &mut track.transitions {
        if fade_clip(tr) == Some(clip) {
            place_edge_fade(tr, &edge);
        }
    }
}

/// Keep each transition between `clip` and its neighbor within the two clips after a regular trim
/// or a non-ripple speed change made `clip` shorter ([`keep_within_clips`]).
fn transitions_stay_within_clips(track: &mut Track, clip: ClipId, frame: Tick) {
    let spans: Vec<Option<(Tick, Tick, Tick)>> =
        track.transitions.iter().map(|tr| clips_span(track, tr).filter(|_| tr.from == Some(clip) || tr.to == Some(clip))).collect();
    for (tr, span) in track.transitions.iter_mut().zip(spans) {
        if let Some(span) = span {
            keep_within_clips(tr, span, frame);
        }
    }
}

fn place(track: &mut Track, item: TrackItem) {
    let idx = track.items.partition_point(|i| i.start <= item.start);
    track.items.insert(idx, item);
}

// ---------------------------------------------------------------------------------------------
// Sequence edits
// ---------------------------------------------------------------------------------------------

fn track_mut(seq: &mut Sequence, id: TrackId) -> Result<&mut Track> {
    seq.track_mut(id).ok_or(EditError::NoTrack(id))
}

/// The clip's track, or [`EditError::Locked`] when that track may not change.
fn unlocked_track(seq: &Sequence, clip: ClipId) -> Result<TrackId> {
    let (tid, _) = seq.find_item(clip).ok_or(EditError::NoItem(clip))?;
    if seq.track(tid).ok_or(EditError::NoTrack(tid))?.locked {
        return Err(EditError::Locked);
    }
    Ok(tid)
}

/// Overwrite edits: each item replaces material on its track.
pub fn overwrite(seq: &mut Sequence, placements: Vec<(TrackId, TrackItem)>, ctx: &mut EditCtx) -> Result<Vec<ClipId>> {
    let mut links = HashMap::new();
    let mut ids = Vec::new();
    for (tid, _) in &placements {
        if track_mut(seq, *tid)?.locked {
            return Err(EditError::Locked);
        }
    }
    for (tid, item) in placements {
        let t = track_mut(seq, tid)?;
        clear_track_range(t, item.range(), ctx, &mut links);
        ids.push(item.id);
        place(t, item);
    }
    Ok(ids)
}

/// Insert edits: open a gap on target tracks and all sync-locked unlocked tracks, then place.
pub fn insert(seq: &mut Sequence, placements: Vec<(TrackId, TrackItem)>, ctx: &mut EditCtx) -> Result<Vec<ClipId>> {
    if placements.is_empty() {
        return Err(EditError::Nothing);
    }
    for (tid, _) in &placements {
        if track_mut(seq, *tid)?.locked {
            return Err(EditError::Locked);
        }
    }
    let targets: Vec<TrackId> = placements.iter().map(|p| p.0).collect();
    let (at, dur) = insert_gap(seq, &placements);
    let mut links = HashMap::new();
    for t in seq.all_tracks_mut() {
        if !t.locked && (targets.contains(&t.id) || t.sync_lock) {
            insert_track_gap(t, at, dur, ctx, &mut links);
        }
    }
    for ct in seq.caption_tracks.iter_mut().filter(|c| !c.locked && c.sync_lock) {
        captions::insert_gap(ct, at, dur, ctx);
    }
    let mut ids = Vec::new();
    for (tid, item) in placements {
        let t = track_mut(seq, tid)?;
        ids.push(item.id);
        place(t, item);
    }
    Ok(ids)
}

/// The gap [`insert`] opens for `placements`: where it starts and how long it is. Audio may start
/// or end between two frames; a gap that opens on a video track covers whole frames so later video
/// stays on the frame grid (the audio keeps less than a frame of silence).
pub fn insert_gap(seq: &Sequence, placements: &[(TrackId, TrackItem)]) -> (Tick, Tick) {
    let start = placements.iter().map(|p| p.1.start).min().unwrap_or_default();
    let stop = placements.iter().map(|p| p.1.end()).max().unwrap_or_default();
    let on_video = seq.video_tracks.iter().any(|t| !t.locked && (t.sync_lock || placements.iter().any(|p| p.0 == t.id)));
    let (at, stop) = if on_video { whole_frames(seq.settings.frame_rate, start, stop) } else { (start, stop) };
    (at, stop - at)
}

/// The whole frames that cover `start..stop`: `start` down and `stop` up to a frame boundary.
fn whole_frames(rate: FrameRate, start: Tick, stop: Tick) -> (Tick, Tick) {
    let up = rate.snap(stop);
    let up = if up < stop { rate.tick_of(rate.frame_at(stop).saturating_add(1)) } else { up };
    (rate.snap(start), up)
}

/// Add Edit (razor) at `t` on the given tracks (all unlocked tracks when empty). Returns new ids.
pub fn razor(seq: &mut Sequence, tracks: &[TrackId], t: Tick, ctx: &mut EditCtx) -> Vec<ClipId> {
    let mut links = HashMap::new();
    let mut out = Vec::new();
    for tr in seq.all_tracks_mut() {
        if tr.locked || (!tracks.is_empty() && !tracks.contains(&tr.id)) {
            continue;
        }
        if let Some(id) = split_track_at(tr, t, ctx, &mut links) {
            out.push(id);
        }
    }
    out
}

/// Razor only the given items (and their linked partners if listed) at `t`.
pub fn razor_items(seq: &mut Sequence, items: &[ClipId], t: Tick, ctx: &mut EditCtx) -> Vec<ClipId> {
    let tracks: Vec<TrackId> = items.iter().filter_map(|c| seq.find_item(*c).map(|(tid, _)| tid)).collect();
    let mut links = HashMap::new();
    let mut out = Vec::new();
    for tr in seq.all_tracks_mut() {
        if tr.locked || !tracks.contains(&tr.id) {
            continue;
        }
        // only split if the item at t is one of ours
        if tr.item_at(t).is_some_and(|i| items.contains(&i.id))
            && let Some(id) = split_track_at(tr, t, ctx, &mut links)
        {
            out.push(id);
        }
    }
    out
}

/// Lift: remove `range` on tracks, leaving a gap.
pub fn lift(seq: &mut Sequence, tracks: &[TrackId], range: TimeRange, ctx: &mut EditCtx) -> Vec<ClipId> {
    let mut links = HashMap::new();
    let mut removed = Vec::new();
    for tr in seq.all_tracks_mut() {
        if !tr.locked && tracks.contains(&tr.id) {
            removed.extend(clear_track_range(tr, range, ctx, &mut links));
        }
    }
    removed
}

/// Extract: remove `range` on targeted and sync-locked tracks and close the gap.
pub fn extract(seq: &mut Sequence, tracks: &[TrackId], range: TimeRange, ctx: &mut EditCtx) -> Vec<ClipId> {
    let mut links = HashMap::new();
    let mut removed = Vec::new();
    for tr in seq.all_tracks_mut() {
        if tr.locked || !(tracks.contains(&tr.id) || tr.sync_lock) {
            continue;
        }
        removed.extend(clear_track_range(tr, range, ctx, &mut links));
        shift_track_from(tr, range.end(), -range.duration);
    }
    for ct in seq.caption_tracks.iter_mut().filter(|c| !c.locked && c.sync_lock) {
        captions::extract_range(ct, range);
    }
    removed
}

/// Delete track items (leaving gaps).
pub fn delete_items(seq: &mut Sequence, items: &[ClipId]) -> usize {
    let items: HashSet<ClipId> = items.iter().copied().collect();
    let mut n = 0;
    for tr in seq.all_tracks_mut() {
        if tr.locked {
            continue;
        }
        let before = tr.items.len();
        tr.items.retain(|i| !items.contains(&i.id));
        n += before - tr.items.len();
        remove_orphan_transitions(tr);
    }
    n
}

/// The stretches a ripple delete of `items` closes, in time order: the time the deleted items
/// covered, less whatever stays on the tracks that lose an item. Every such track then moves up
/// by the same amount, into time that is free on all of them, so later clips stay in sync and
/// nothing is overwritten. A clip and its linked sound with a split edit have different edges;
/// closing each one's own range would move the tracks twice. Locked tracks lose nothing and do
/// not count.
fn ripple_delete_spans(seq: &Sequence, items: &HashSet<ClipId>) -> Vec<TimeRange> {
    let (mut deleted, mut kept) = (Vec::new(), Vec::new());
    for tr in seq.all_tracks().filter(|t| !t.locked && t.items.iter().any(|i| items.contains(&i.id))) {
        for i in &tr.items {
            if items.contains(&i.id) { deleted.push(i.range()) } else { kept.push(i.range()) }
        }
    }
    let kept = merged(kept);
    let mut spans = Vec::new();
    for r in merged(deleted) {
        let mut at = r.start;
        for k in kept.iter().filter(|k| k.overlaps(&r)) {
            if k.start > at {
                spans.push(TimeRange::from_bounds(at, k.start));
            }
            at = at.max(k.end());
        }
        if at < r.end() {
            spans.push(TimeRange::from_bounds(at, r.end()));
        }
    }
    spans
}

/// How the UI names a track: `V1`, `A2` (by position), else its name.
pub fn track_label(seq: &Sequence, id: TrackId) -> String {
    if let Some(i) = seq.video_tracks.iter().position(|t| t.id == id) {
        return format!("V{}", i + 1);
    }
    if let Some(i) = seq.audio_tracks.iter().position(|t| t.id == id) {
        return format!("A{}", i + 1);
    }
    seq.track(id).map(|t| t.name.clone()).unwrap_or_else(|| format!("track {}", id.0))
}

/// `ranges` in time order, with the ones that touch or overlap joined.
fn merged(mut ranges: Vec<TimeRange>) -> Vec<TimeRange> {
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<TimeRange> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end() => *last = TimeRange::from_bounds(last.start, last.end().max(r.end())),
            _ => out.push(r),
        }
    }
    out
}

/// Ripple delete track items: remove them and close the resulting gaps. Returns the stretches
/// that were closed, in time order: each ends where its gap ends, and is the gap floored to whole
/// frames when video or captions need it ([`ripple_plan`]). Refused when no gap can close (what
/// stays on the items' tracks covers all of their time, or each gap is shorter than one frame):
/// that would be a plain delete.
pub fn ripple_delete_items(seq: &mut Sequence, items: &[ClipId]) -> Result<Vec<TimeRange>> {
    // Collect the tracks that lose an item (each item on the first track that holds it, as
    // `Sequence::find_item` finds it); the gaps close right-to-left.
    let wanted: HashSet<ClipId> = items.iter().copied().collect();
    let mut owner: HashMap<ClipId, TrackId> = HashMap::with_capacity(wanted.len());
    for tr in seq.all_tracks() {
        for i in tr.items.iter().filter(|i| wanted.contains(&i.id)) {
            owner.entry(i.id).or_insert(tr.id);
        }
    }
    let mut affected: HashSet<TrackId> = HashSet::new();
    for c in items {
        affected.insert(*owner.get(c).ok_or(EditError::NoItem(*c))?);
    }
    let spans = ripple_delete_spans(seq, &wanted);
    if spans.is_empty() && !items.is_empty() {
        let locked = affected.iter().all(|t| seq.track(*t).is_some_and(|tr| tr.locked));
        return Err(if locked { EditError::Locked } else { EditError::Other("no gap can close: other clips on these tracks cover the deleted time".into()) });
    }
    let mut work = seq.clone();
    // read before the delete: the captions of a deleted sound go by the stretch that closes, not by the music under it
    let voices = caption_voices(seq);
    delete_items(&mut work, items);
    let mut closed = Vec::with_capacity(spans.len());
    for span in spans.iter().rev() {
        let ripple = ripple_plan(&work, *span, |t| affected.contains(&t), &voices)?;
        if ripple.closes.duration <= Tick::ZERO {
            continue;
        }
        move_clips_left(&mut work, &ripple.moving, ripple.closes.duration);
        close_captions(&mut work, &ripple);
        closed.push(ripple.closes);
    }
    if closed.is_empty() && !spans.is_empty() {
        return Err(EditError::Other(SHORTER_THAN_A_FRAME.into()));
    }
    closed.reverse();
    *seq = work;
    Ok(closed)
}

const SHORTER_THAN_A_FRAME: &str = "the gap is shorter than one frame: video and captions stay on frames, so nothing can close";

/// Whether a ripple delete moves this caption track: it is unlocked and its Sync Lock is on.
pub fn follows_ripple(track: &CaptionTrack) -> bool {
    !track.locked && track.sync_lock
}

/// What a ripple does with a caption whose sounds ([`caption_voices`]) decide for it. Any other loses the stretch that
/// closes, as the clips do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    /// They do not move: the caption stays too, uncut.
    Stay,
    /// They move, and one starts inside the stretch or before it (a J-cut, with its picture): the caption moves by the
    /// same length, uncut.
    Move,
}

/// How a ripple closes a gap ([`ripple_plan`]).
struct Ripple {
    /// The part of the gap that closes.
    closes: TimeRange,
    /// The clips that move left by its length.
    moving: HashSet<ClipId>,
    /// The captions that go with their voice.
    captions: HashMap<ClipId, Follow>,
}

/// The clips of `track` that share time with `range`, with how much.
fn shares(track: &Track, range: TimeRange) -> impl Iterator<Item = (&TrackItem, Tick)> {
    // items are sorted by start and do not overlap
    let first = track.items.partition_point(|i| i.end() <= range.start);
    let under = track.items[first..].iter().take_while(move |i| i.start < range.end());
    under.filter(|i| i.enabled).map(move |i| (i, i.end().min(range.end()) - i.start.max(range.start)))
}

/// The sounds a caption is over ([`caption_voices`]).
struct Voices {
    /// The ones it may be the words of: they decide what a ripple does with it.
    count: Vec<ClipId>,
    /// The untyped ones that do not count, as another one is typed Dialogue.
    beside: Vec<ClipId>,
}

/// The sounds each caption that a ripple takes along may be the words of.
///
/// Muted tracks, clips that are switched off and clips typed Music, SFX or Ambience in Essential Sound are none. Of the
/// others each track gives one where it has sound under at least half of the caption: the clip under most of it. When
/// clips typed Dialogue are under the caption only those count, also under less of it.
///
/// A caption over none, or over too little (the edge of a sound between two frames), is not in the answer.
fn caption_voices(seq: &Sequence) -> HashMap<ClipId, Voices> {
    let kind = |i: &TrackItem| i.essential.as_ref().map(|e| e.kind);
    let tracks: Vec<&Track> = seq.audio_tracks.iter().filter(|t| t.enabled && !t.muted).collect();
    let frame = shortest_caption(seq.settings.frame_rate);
    let voices = |caption: &Caption| {
        let range = TimeRange::new(caption.start, caption.duration);
        // the clip of a track under most of the caption, where the track covers at least `least` of it
        let under = |track: &&Track, counts: &dyn Fn(Option<AudioType>) -> bool, least: Tick| {
            let mut covered = Tick::ZERO;
            let mut most: Option<(ClipId, Tick)> = None;
            for (clip, share) in shares(track, range).filter(|(i, _)| counts(kind(i))) {
                covered += share;
                most = most.filter(|m| m.1 >= share).or(Some((clip.id, share)));
            }
            most.filter(|_| covered >= least).map(|(clip, _)| clip)
        };
        let half = Tick(caption.duration.0 - caption.duration.0 / 2);
        let dialogue = |kind| kind == Some(AudioType::Dialogue);
        let speech = |kind: Option<AudioType>| kind.is_none() || dialogue(kind);
        let looks: [(&dyn Fn(Option<AudioType>) -> bool, Tick); 3] = [(&dialogue, half), (&dialogue, frame), (&speech, half)];
        let mut found = looks.map(|(counts, least)| tracks.iter().filter_map(|t| under(t, counts, least)).collect::<Vec<_>>()).into_iter();
        let count = found.find(|sounds| !sounds.is_empty())?;
        let beside = found.next_back().unwrap_or_default().into_iter().filter(|id| !count.contains(id)).collect();
        Some(Voices { count, beside })
    };
    let captions = seq.caption_tracks.iter().filter(|c| follows_ripple(c)).flat_map(|c| &c.captions);
    captions.filter_map(|c| Some((c.id, voices(c)?))).collect()
}

/// What closing `gap` does with the captions whose sounds (`voices`) agree: `moving` are the clips that move, `edited`
/// the tracks the gap is on. Not in the answer, so losing the stretch as the clips do, is a caption
/// - one of whose sounds was deleted, or closes up itself in the stretch the caption reaches into,
/// - whose sounds all start after the gap and move,
/// - over sounds of which some stay and some move, and one over nothing but such a sound: one that for most of its
///   captions after the gap disagrees with another, such as a music bed under talk that moves.
fn captions_with_voices(
    seq: &Sequence,
    gap: TimeRange,
    moving: &HashSet<ClipId>,
    edited: impl Fn(TrackId) -> bool,
    voices: &HashMap<ClipId, Voices>,
) -> HashMap<ClipId, Follow> {
    if voices.is_empty() {
        return HashMap::new();
    }
    let sounds: HashMap<ClipId, (&Track, &TrackItem)> = seq.audio_tracks.iter().flat_map(|t| t.items.iter().map(move |i| (i.id, (t, i)))).collect();
    let closes_up: HashSet<TrackId> =
        seq.audio_tracks.iter().filter(|t| !t.locked && edited(t.id) || t.items.iter().any(|i| moving.contains(&i.id))).map(|t| t.id).collect();
    // for each sound under a caption past the gap: for how many of them the others do as it does, and for how many not
    let mut agrees: HashMap<ClipId, (usize, usize)> = HashMap::new();
    let mut found: Vec<(&Caption, &[ClipId])> = Vec::new();
    let captions = seq.caption_tracks.iter().filter(|c| follows_ripple(c)).flat_map(|c| &c.captions);
    for caption in captions.filter(|c| c.end() > gap.start) {
        let Some(Voices { count: over, beside }) = voices.get(&caption.id) else { continue };
        let moves = |id: &ClipId| moving.contains(id);
        let same = over.iter().all(|id| sounds.contains_key(id) && moves(id) == moves(&over[0]));
        // in the stretch itself the talk may be gone already, so only what comes after it tells a voice from music
        for id in over.iter().chain(beside).filter(|_| caption.end() > gap.end()) {
            let (with, against) = agrees.entry(*id).or_default();
            *if same && moves(id) == moves(&over[0]) { with } else { against } += 1;
        }
        if same {
            found.push((caption, over));
        }
    }
    let follow = |caption: &Caption, over: &[ClipId]| {
        if over.iter().any(|id| agrees.get(id).is_some_and(|(with, against)| against > with)) {
            return None;
        }
        let mut over = over.iter().filter_map(|id| sounds.get(id)).peekable();
        if moving.contains(&over.peek()?.1.id) {
            return over.any(|(_, sound)| sound.start < gap.end()).then_some(Follow::Move);
        }
        let inside = TimeRange::from_bounds(caption.start.max(gap.start), caption.end().min(gap.end()).max(caption.start.max(gap.start)));
        let stays = |track: &Track| {
            let left = shares(track, inside).filter(|(i, _)| !moving.contains(&i.id)).fold(Tick::ZERO, |sum, (_, share)| sum + share);
            !closes_up.contains(&track.id) || left >= inside.duration - left
        };
        over.all(|(track, _)| stays(track)).then_some(Follow::Stay)
    };
    found.into_iter().filter_map(|(caption, over)| Some((caption.id, follow(caption, over)?))).collect()
}

/// Close the stretch of `ripple` on the caption tracks that follow a ripple delete ([`captions::extract_range`]); the
/// captions that go with their voice do so instead, and none of them is cut or lost ([`give_way`]).
///
/// Captions stand on frames, so where a sound edge puts the span between two frames they lose the same length from the
/// frame before it. The captions the stretch touches decide: when one of them is off the frame grid already (after a
/// change of the sequence's frame rate, or a ripple speed change), the track loses exactly the span, as the clips do.
/// What is left of a caption the stretch took from goes too when it is shorter than a frame.
fn close_captions(seq: &mut Sequence, ripple: &Ripple) {
    let rate = seq.settings.frame_rate;
    let span = ripple.closes;
    let floored = TimeRange::new(rate.snap(span.start), span.duration);
    for track in seq.caption_tracks.iter_mut().filter(|c| follows_ripple(c)) {
        let starts: HashMap<ClipId, Tick> = track.captions.iter().map(|c| (c.id, c.start)).collect();
        let (with_voice, rest): (Vec<Caption>, Vec<Caption>) =
            std::mem::take(&mut track.captions).into_iter().partition(|c| ripple.captions.contains_key(&c.id));
        track.captions = rest;
        // later captions move by the same length either way, so they have no say
        let mut touched = track.captions.iter().filter(|c| c.end() > floored.start && c.start < span.end());
        let on_frames = touched.all(|c| on_the_frames(rate, c));
        let taken = if on_frames { floored } else { span };
        let cut: HashSet<ClipId> = track.captions.iter().filter(|c| c.start < taken.end() && c.end() > taken.start).map(|c| c.id).collect();
        captions::extract_range(track, taken);
        let shortest = shortest_caption(rate);
        track.captions.retain(|c| c.duration >= shortest || !cut.contains(&c.id));
        if with_voice.is_empty() {
            continue;
        }
        let (mut stay, mut moved): (Vec<Caption>, Vec<Caption>) =
            std::mem::take(&mut track.captions).into_iter().partition(|c| starts.get(&c.id) == Some(&c.start));
        for mut caption in with_voice {
            if ripple.captions.get(&caption.id) == Some(&Follow::Move) {
                caption.start -= span.duration;
                moved.push(caption);
            } else {
                stay.push(caption);
            }
        }
        stay.sort_by_key(|c| c.start);
        moved.sort_by_key(|c| c.start);
        give_way(&stay, &mut moved, shortest);
        track.captions = stay;
        track.captions.append(&mut moved);
        track.sort();
    }
}

/// Makes room for `stay` among the `moved` captions, both in time order: a moved one that would lie on one that stays, on
/// a moved one before it or before the start of the sequence starts later, and ends where the next one that stays
/// begins. It keeps its end when that leaves at least `shortest`, else its length. None goes.
fn give_way(stay: &[Caption], moved: &mut [Caption], shortest: Tick) {
    let mut free = Tick::ZERO;
    for caption in moved {
        let mut start = caption.start.max(free);
        let first = stay.partition_point(|s| s.end() <= start);
        let mut ahead = stay.iter().skip(first).peekable();
        let end = loop {
            if let Some(on) = ahead.next_if(|s| s.start <= start) {
                start = start.max(on.end());
                continue;
            }
            let wanted = if caption.end() - start >= shortest { caption.end() } else { start + caption.duration };
            let end = ahead.peek().map_or(wanted, |next| wanted.min(next.start));
            if end - start >= shortest.min(caption.duration) {
                break end;
            }
            start = ahead.next().map_or(start, |next| next.end());
        };
        (caption.start, caption.duration) = (start, end - start);
        free = end;
    }
}

/// Whether a caption starts and ends on frames of `rate`. One that does not (after a change of the sequence's frame
/// rate, or a ripple speed change) gives no reason to close a gap by whole frames where it only reaches across it.
fn on_the_frames(rate: FrameRate, caption: &Caption) -> bool {
    rate.snap(caption.start) == caption.start && rate.snap(caption.end()) == caption.end()
}

/// The least a cut may leave of a caption: one frame. At a rate with no whole-tick frame, a one-frame caption can be a
/// tick short of `frame_duration`.
fn shortest_caption(rate: FrameRate) -> Tick {
    rate.frame_duration() - Tick(1)
}

/// The part of `gap` a ripple may close by moving what starts at or after its end left. Edit Audio
/// Between Frames lets an audio edge, and so a gap, stand between two frames; video, transitions
/// and captions stay on frames. So when the tracks `tracks` picks hold video that would move, or
/// the caption tracks `captions` picks hold captions that would, the shift is the gap floored to
/// whole frames and the audio keeps the rest as a gap. The result ends where `gap` ends; it is
/// empty when the gap is shorter than one frame.
pub fn frame_safe_gap(seq: &Sequence, gap: TimeRange, tracks: impl Fn(&Track) -> bool, captions: impl Fn(&CaptionTrack) -> bool) -> TimeRange {
    let at = gap.end();
    let video = seq.video_tracks.iter().filter(|&t| tracks(t)).any(|t| t.items.iter().any(|i| i.start >= at) || t.transitions.iter().any(|x| x.end() > at));
    let caps = seq.caption_tracks.iter().filter(|&c| captions(c)).any(|c| c.captions.iter().any(|x| x.start >= at));
    if !(video || caps) {
        return gap;
    }
    TimeRange::from_bounds(at - seq.settings.frame_rate.snap(gap.duration), at)
}

/// How a Ripple Delete closes `gap`, which is empty on the `edited` tracks: the part of it that closes and the clips
/// that move left by its length. It is whole frames when video moves, or when the exact length would leave a caption of
/// an unlocked, sync-locked caption track off the frames: a later one, or at least a frame of one that stands on the
/// frames and reaches into or past a gap between two frames. One that stays with its voice (`voices`, [`Follow`]) has no
/// say.
///
/// On the edited and the sync-locked tracks a clip that starts before the gap stays where it is, also when it runs on
/// into the gap (a music bed), and a clip that starts in or after it moves. Linked clips stay together: the clip on
/// the edited track decides, or the first track's one when none is there. Refused when a clip would land on another
/// one or before the start of the sequence, naming all of them. Locked tracks take no part.
fn ripple_plan(seq: &Sequence, gap: TimeRange, edited: impl Fn(TrackId) -> bool, voices: &HashMap<ClipId, Voices>) -> Result<Ripple> {
    let mut tracks: Vec<&Track> = seq.all_tracks().filter(|t| !t.locked && (edited(t.id) || t.sync_lock)).collect();
    tracks.sort_by_key(|t| !edited(t.id));
    // link: the track that decides for it, and its clips there
    let mut deciding: HashMap<u64, (TrackId, Vec<&TrackItem>)> = HashMap::new();
    for t in &tracks {
        for i in &t.items {
            let Some(link) = i.link else { continue };
            let (on, clips) = deciding.entry(link).or_insert_with(|| (t.id, Vec::new()));
            if *on == t.id {
                clips.push(i);
            }
        }
    }
    let shared = |a: &TrackItem, b: &TrackItem| (a.end().min(b.end()) - a.start.max(b.start)).max(Tick::ZERO);
    let moves = |t: &Track, i: &TrackItem| {
        // several clips can share one link: the one it plays with longest decides, else the nearest
        let partner = i.link.and_then(|l| deciding.get(&l)).filter(|(on, _)| *on != t.id);
        let partner = partner.and_then(|(_, clips)| clips.iter().min_by_key(|p| (-shared(p, i).0, (p.start.0 - i.start.0).abs())));
        partner.map_or(i.start, |p| p.start) >= gap.start
    };
    let moving: HashSet<ClipId> = tracks.iter().flat_map(|t| t.items.iter().filter(|i| moves(t, i)).map(|i| i.id)).collect();
    let rate = seq.settings.frame_rate;
    // What the exact length would leave off the frames: a later caption, or one on the frames that reaches past the
    // stretch taken out from the frame before (`close_captions`) and keeps at least a frame. The others are cut on a
    // frame, go, or are off the frames already.
    let cut = TimeRange::new(rate.snap(gap.start), gap.duration);
    let captions = captions_with_voices(seq, gap, &moving, &edited, voices);
    let left_off = |x: &Caption| {
        match captions.get(&x.id) {
            Some(Follow::Stay) => return false,
            Some(Follow::Move) => return on_the_frames(rate, x),
            None => {}
        }
        let kept = (cut.start - x.start).max(Tick::ZERO) + (x.end() - cut.end());
        x.end() > cut.end() && (x.start >= gap.end() || (on_the_frames(rate, x) && (x.start >= cut.end() || kept >= shortest_caption(rate))))
    };
    let on_frames = tracks.iter().any(|t| t.kind == TrackKind::Video && t.items.iter().any(|i| moving.contains(&i.id)))
        || seq.caption_tracks.iter().filter(|c| follows_ripple(c)).any(|c| c.captions.iter().any(left_off));
    // counted from the gap's start: at a rate with no whole-tick frame, N frames can be a tick short of N frame lengths
    let by = if on_frames { whole_frames_from(rate, gap.start, gap.duration) } else { gap.duration };
    let blocked = clips_in_the_way(seq, &tracks, &moving, by);
    if !blocked.is_empty() {
        const NAMED: usize = 6;
        let more = blocked.len().saturating_sub(NAMED);
        let mut text = blocked.into_iter().take(NAMED).collect::<Vec<_>>().join("; ");
        if more > 0 {
            text.push_str(&format!("; and {more} more"));
        }
        return Err(EditError::RippleBlocked(text));
    }
    Ok(Ripple { closes: TimeRange::from_bounds(gap.end() - by, gap.end()), moving, captions })
}

/// The collisions of moving the `moving` clips of `tracks` left by `by`, in words, one for each clip in the way.
fn clips_in_the_way(seq: &Sequence, tracks: &[&Track], moving: &HashSet<ClipId>, by: Tick) -> Vec<String> {
    let mut found = Vec::new();
    for t in tracks {
        let label = track_label(seq, t.id);
        let start = |i: &TrackItem| if moving.contains(&i.id) { i.start - by } else { i.start };
        let mut clips: Vec<&TrackItem> = t.items.iter().collect();
        clips.sort_by_key(|i| start(i));
        // the clip that reaches furthest so far
        let mut last: Option<&TrackItem> = None;
        for i in clips {
            if start(i) < Tick::ZERO {
                found.push(format!("{label} \u{201c}{}\u{201d} would start before the sequence does", i.name));
            }
            if let Some(l) = last.filter(|l| start(l) + l.duration > start(i)) {
                let (moved, other) = if moving.contains(&i.id) { (i, l) } else { (l, i) };
                found.push(format!("{label} \u{201c}{}\u{201d} would land on \u{201c}{}\u{201d}", moved.name, other.name));
            }
            if last.is_none_or(|l| start(i) + i.duration > start(l) + l.duration) {
                last = Some(i);
            }
        }
    }
    found
}

/// Move `clips` left by `by` with the transitions into them and their fades out.
fn move_clips_left(seq: &mut Sequence, clips: &HashSet<ClipId>, by: Tick) {
    for t in seq.all_tracks_mut() {
        t.items.iter_mut().filter(|i| clips.contains(&i.id)).for_each(|i| i.start -= by);
        t.transitions.iter_mut().filter(|x| x.to.or(x.from).is_some_and(|c| clips.contains(&c))).for_each(|x| x.start -= by);
        t.sort();
    }
}

/// Close the gap containing `t` on a track (Ripple Delete on a gap): what starts in or after it moves left on every
/// sync-locked track, and a clip that starts before it stays ([`ripple_plan`]). Captions on unlocked, sync-locked
/// caption tracks go with the sound they are over ([`Follow`]), as in a ripple delete of clips; those over none lose the
/// closed stretch: a later one moves, one inside it goes, one across an edge of it is cut back. Returns the stretch that
/// closed.
pub fn close_gap(seq: &mut Sequence, track: TrackId, t: Tick) -> Result<TimeRange> {
    let ripple = gap_plan(seq, track, t)?;
    move_clips_left(seq, &ripple.moving, ripple.closes.duration);
    close_captions(seq, &ripple);
    Ok(ripple.closes)
}

/// The gap on `track` at `t` that [`close_gap`] would close (its whole frames when video or captions need it,
/// see [`ripple_plan`]), or why it can't (a locked track, no gap there, a gap shorter than one
/// frame, clips that would land on others). Changes nothing, so menus can grey out Ripple Delete
/// on a gap that won't close (#2960).
pub fn closable_gap(seq: &Sequence, track: TrackId, t: Tick) -> Result<TimeRange> {
    gap_plan(seq, track, t).map(|ripple| ripple.closes)
}

/// [`closable_gap`] with the clips that move and what the captions do.
fn gap_plan(seq: &Sequence, track: TrackId, t: Tick) -> Result<Ripple> {
    let tr = seq.track(track).ok_or(EditError::NoTrack(track))?;
    if tr.locked {
        // the other tracks would move while this one stayed put
        return Err(EditError::Locked);
    }
    if tr.item_at(t).is_some() {
        return Err(EditError::Nothing);
    }
    let prev_end = tr.items.iter().filter(|i| i.end() <= t).map(|i| i.end()).max().unwrap_or(Tick::ZERO);
    let next_start = tr.items.iter().filter(|i| i.start > t).map(|i| i.start).min().ok_or(EditError::Nothing)?;
    let ripple = ripple_plan(seq, TimeRange::from_bounds(prev_end, next_start), |t| t == track, &caption_voices(seq))?;
    if ripple.closes.duration <= Tick::ZERO {
        return Err(EditError::Other(SHORTER_THAN_A_FRAME.into()));
    }
    Ok(ripple)
}

/// Move items by (track, time) offsets with overwrite (default drag) or insert (Cmd-drag) semantics.
/// `moves`: (item, destination track, new start).
pub fn move_items(seq: &mut Sequence, moves: &[(ClipId, TrackId, Tick)], insert_mode: bool, ctx: &mut EditCtx) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for (clip, _, _) in moves {
        if !seen.insert(*clip) {
            return Err(EditError::Other(format!("clip {} is listed more than once in this move", clip.0)));
        }
    }
    let mut work = seq.clone();
    let mut placed = Vec::new();
    for (c, dest, start) in moves {
        let (src, it) = work.find_item(*c).ok_or(EditError::NoItem(*c))?;
        if work.track(src).is_some_and(|t| t.locked) {
            return Err(EditError::Locked);
        }
        let mut it = it.clone();
        if work.track(*dest).ok_or(EditError::NoTrack(*dest))?.locked {
            return Err(EditError::Locked);
        }
        it.start = (*start).max(Tick::ZERO);
        placed.push((*dest, it));
    }
    let carried = carried_transitions(&work, &placed);
    // a transition whose partner stays behind is dropped, as in Premiere
    delete_items(&mut work, &moves.iter().map(|m| m.0).collect::<Vec<_>>());
    if insert_mode {
        insert(&mut work, placed, ctx)?;
    } else {
        overwrite(&mut work, placed, ctx)?;
    }
    for (dest, tr) in carried {
        let t = track_mut(&mut work, dest)?;
        if [tr.from, tr.to].into_iter().flatten().all(|c| t.item(c).is_some()) {
            t.transitions.push(tr);
            t.sort();
        }
    }
    *seq = work;
    Ok(())
}

/// Copy items to (track, time) with overwrite or insert semantics, leaving the originals where
/// they are (Option-drag). `moves`: (item, destination track, start of the copy). The copies get
/// new ids; copies of linked clips are linked to each other, not to the originals, and the
/// transitions that would travel with a move are copied with them. Returns the copies' ids in
/// the order of `moves`.
pub fn copy_items(seq: &mut Sequence, moves: &[(ClipId, TrackId, Tick)], insert_mode: bool, ctx: &mut EditCtx) -> Result<Vec<ClipId>> {
    let mut work = seq.clone();
    let mut placed = Vec::new();
    for (c, dest, start) in moves {
        let (_, it) = work.find_item(*c).ok_or(EditError::NoItem(*c))?;
        let mut it = it.clone();
        if work.track(*dest).ok_or(EditError::NoTrack(*dest))?.locked {
            return Err(EditError::Locked);
        }
        it.start = (*start).max(Tick::ZERO);
        placed.push((*dest, it));
    }
    // worked out on the original ids, then moved over to the copies (only transitions whose every
    // clip is copied travel; one whose partner stays with the originals is not duplicated)
    let carried = carried_transitions(&work, &placed);
    let mut ids = HashMap::new();
    let mut links = HashMap::new();
    let mut groups = HashMap::new();
    for (_, it) in &mut placed {
        let id = ClipId(ctx.alloc());
        ids.insert(it.id, id);
        it.id = id;
        if let Some(l) = it.link {
            it.link = Some(*links.entry(l).or_insert_with(|| ctx.alloc()));
        }
        // copies of grouped clips form a group of their own, never one with the originals
        if let Some(g) = it.group {
            it.group = Some(*groups.entry(g).or_insert_with(|| ctx.alloc()));
        }
    }
    // a copy whose linked partner is not copied is not linked
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for l in placed.iter().filter_map(|(_, it)| it.link) {
        *counts.entry(l).or_default() += 1;
    }
    for (_, it) in &mut placed {
        if it.link.is_some_and(|l| counts.get(&l).copied().unwrap_or(0) < 2) {
            it.link = None;
        }
    }
    let out = if insert_mode { insert(&mut work, placed, ctx)? } else { overwrite(&mut work, placed, ctx)? };
    for (dest, mut tr) in carried {
        tr.id = TransitionId(ctx.alloc());
        tr.from = tr.from.and_then(|c| ids.get(&c).copied());
        tr.to = tr.to.and_then(|c| ids.get(&c).copied());
        let t = track_mut(&mut work, dest)?;
        if [tr.from, tr.to].into_iter().flatten().all(|c| t.item(c).is_some()) && (tr.from.is_some() || tr.to.is_some()) {
            t.transitions.push(tr);
            t.sort();
        }
    }
    *seq = work;
    Ok(out)
}

/// The transitions that travel with a move (#227, #374): only those whose every clip moves, onto
/// one track and by one offset (a fade at a moved clip's edge, or the cut between two clips that
/// move together), shifted to where those clips land. A transition whose partner stays behind is
/// dropped, as in Premiere (the drag preview leaves it where it is until the release).
fn carried_transitions(seq: &Sequence, placed: &[(TrackId, TrackItem)]) -> Vec<(TrackId, Transition)> {
    let landing = |c: ClipId| {
        let (dest, it) = placed.iter().find(|(_, it)| it.id == c)?;
        let (_, old) = seq.find_item(c)?;
        Some((*dest, it.start - old.start))
    };
    let mut carried = Vec::new();
    for tr in seq.all_tracks().filter(|t| !t.locked).flat_map(|t| t.transitions.iter()) {
        let endpoints: Vec<ClipId> = [tr.from, tr.to].into_iter().flatten().collect();
        let lands: Vec<(TrackId, Tick)> = endpoints.iter().filter_map(|c| landing(*c)).collect();
        // every clip it sits on must move, onto one track by one offset, or the transition is
        // dropped with the delete below (a partner that stayed behind ends the move)
        if lands.len() == endpoints.len()
            && let Some(&(dest, delta)) = lands.first()
            && lands.iter().skip(1).all(|l| *l == (dest, delta))
        {
            carried.push((dest, Transition { start: tr.start + delta, ..tr.clone() }));
        }
    }
    carried
}

fn media_len(ctx: &EditCtx, item: &TrackItem) -> Option<Tick> {
    if item.frame_hold.is_some() {
        return None;
    }
    (ctx.media_duration)(item.item)
}

/// Media available before a clip's source In (its head handle, media ticks).
fn head(ctx: &EditCtx, item: &TrackItem) -> Tick {
    // media with no length (an image, graphic, or adjustment layer, ..) has no set time,
    // therefore head limit does not apply, like its tail.
    // its source_in may go below 0, which keeps its keyframes true to timeline position (#3367).
    // a frame hold needs no media either: its source_in only places its effects animation and
    // goes below 0 when it is extended to the left.
    if (ctx.media_duration)(item.item).is_none() || item.frame_hold.is_some() {
        return Tick::MAX;
    }
    (item.source_in - (ctx.media_start)(item.item)).max(Tick::ZERO)
}

fn src_of(dur: Tick, speed: f64) -> Tick {
    Tick((dur.0 as f64 * speed.abs()).round() as i64)
}

/// Neighbours on the same track: (previous end, next start).
fn neighbours(track: &Track, id: ClipId) -> (Tick, Tick) {
    neighbours_at(track, track.items.iter().position(|i| i.id == id).unwrap_or(0))
}

/// [`neighbours`] of the clip at `idx`.
fn neighbours_at(track: &Track, idx: usize) -> (Tick, Tick) {
    let prev_end = if idx > 0 { track.items[idx - 1].end() } else { Tick::ZERO };
    let next_start = track.items.get(idx + 1).map(|i| i.start).unwrap_or(Tick::MAX);
    (prev_end, next_start)
}

/// Compute the clamped delta a trim may apply (for UI feedback while dragging).
pub fn clamp_trim(seq: &Sequence, clip: ClipId, edge: Edge, mode: TrimMode, delta: Tick, ctx: &EditCtx) -> Result<Tick> {
    let tid = unlocked_track(seq, clip)?;
    let (_, it) = seq.find_item(clip).ok_or(EditError::NoItem(clip))?;
    let tr = seq.track(tid).ok_or(EditError::NoTrack(tid))?;
    let at = tr.items.iter().position(|i| i.id == it.id).ok_or(EditError::NoItem(clip))?;
    let mut d = clamp_trim_at(tr, at, edge, mode, delta, ctx).ok_or(EditError::NoItem(clip))?;
    // A picture's edges stand on frames: a trim asked between two frames, or stopped by media or a neighbour that ends
    // between two frames, moves the edge by whole frames, toward zero so it stays inside the limit. Audio keeps the
    // time it was given (Edit Audio Between Frames).
    if tr.kind != TrackKind::Audio {
        let frame = seq.settings.frame_rate.frame_duration();
        if frame > Tick::ZERO {
            d = Tick(d.0 / frame.0 * frame.0);
        }
    }
    Ok(d)
}

/// The limits of [`clamp_trim`] for the clip at `at` of `tr`, for a caller that has found it already. It does not look
/// at the lock and does not put a picture's delta on whole frames.
pub fn clamp_trim_at(tr: &Track, at: usize, edge: Edge, mode: TrimMode, delta: Tick, ctx: &EditCtx) -> Option<Tick> {
    let it = tr.items.get(at)?;
    let (prev_end, next_start) = neighbours_at(tr, at);
    let media = media_len(ctx, it);
    let speed = it.speed.abs().max(1e-9);
    let mut d = delta;
    match edge {
        Edge::In => {
            // extending left (d<0) needs media before source_in; shortening needs min duration
            // a reversed clip plays source_out down to source_in, so its In edge consumes media after source_out
            let handle = match (it.reverse, media) {
                (true, Some(m)) => (m - it.source_out()).max(Tick::ZERO),
                (true, None) => Tick::MAX,
                (false, _) => head(ctx, it),
            };
            let max_ext = if handle == Tick::MAX { Tick::MAX } else { Tick((handle.0 as f64 / speed).floor() as i64) };
            // how far left the edge may go on the timeline: to the previous clip, over it to the sequence's start, or
            // anywhere (a ripple trim keeps the start)
            let room = match mode {
                TrimMode::Regular => it.start - prev_end,
                TrimMode::Overwrite => it.start,
                TrimMode::Ripple => Tick::MAX,
                // the end grows instead, up to the next clip
                TrimMode::InPlace => next_start - it.end(),
            };
            let lo = (-room).max(-max_ext);
            let hi = it.duration - ctx.min_duration;
            // a frame hold needs no source head, but a Regular trim still stops at the previous clip
            let lo = match (it.frame_hold.is_some(), mode) {
                (true, TrimMode::Ripple) => Tick::MIN,
                (true, _) => -room,
                (false, _) => lo,
            };
            // a clip shorter than a frame (audio cut between frames) has to grow, as far as it can
            d = d.clamp(lo, hi.max(lo));
        }
        Edge::Out => {
            let lo = -(it.duration - ctx.min_duration);
            let mut hi = match mode {
                TrimMode::Regular => next_start - it.end(),
                // the start grows back instead, up to the previous clip
                TrimMode::InPlace => it.start - prev_end,
                _ => Tick::MAX,
            };
            if it.reverse && it.frame_hold.is_none() {
                // a reversed clip's Out edge consumes media before source_in
                hi = hi.min(Tick((head(ctx, it).0 as f64 / speed).floor() as i64));
            } else if let Some(m) = media {
                let remain = Tick(((m - it.source_out()).0 as f64 / speed).floor() as i64);
                hi = hi.min(remain);
            }
            d = d.clamp(lo, hi.max(lo));
        }
    }
    Some(d)
}

/// What moving one edge by `d` (already clamped) does to the item itself: its length, the media
/// it starts at (a reversed clip consumes media from its other end; a frame hold's picture stays,
/// but its effects animate from `source_in` unless Hold Filters is on), and, for the In edge with
/// `move_start`, where it starts. The trims and the timeline's live trim preview share it, so the
/// preview shows the media the edit will keep (#374).
pub fn move_edge(it: &mut TrackItem, edge: Edge, d: Tick, move_start: bool) {
    let speed = it.speed.abs();
    match edge {
        Edge::In => {
            if !it.reverse && !(it.frame_hold.is_some() && it.hold_filters) {
                it.source_in += src_of(d, speed);
            }
            it.duration -= d;
            if move_start {
                it.start += d;
            }
        }
        Edge::Out => {
            if it.reverse {
                it.source_in -= src_of(d, speed);
            }
            it.duration += d;
        }
    }
}

/// A ripple trim moved later material by `shift` from `cut` (the edited edge's old position): the
/// sync-locked caption tracks follow it, as they do for insert, extract and ripple delete. A longer
/// clip opens a gap at the cut; a shorter one extracts the stretch that closes.
fn captions_follow_ripple(seq: &mut Sequence, edge: Edge, cut: Tick, shift: Tick, ctx: &mut EditCtx) {
    for ct in seq.caption_tracks.iter_mut().filter(|c| !c.locked && c.sync_lock) {
        if shift > Tick::ZERO {
            captions::insert_gap(ct, cut, shift, ctx);
        } else if shift < Tick::ZERO {
            let closing = if edge == Edge::In { TimeRange::new(cut, -shift) } else { TimeRange::new(cut + shift, -shift) };
            captions::extract_range(ct, closing);
        }
    }
}

/// Sync-locked captions after a ripple speed change of the clips that spanned `start..old_end` and
/// are now `delta` longer (`spans`, one per member of a linked group): a speed change plays all of
/// a clip's material, faster or slower, so the captions over it are retimed with it (none is cut),
/// and the captions after the clips move by `shift` with the later clips. A caption across a
/// clip's end keeps its end with the later clips.
fn captions_follow_speed(seq: &mut Sequence, spans: &[(Tick, Tick, Tick)], shift: Tick) {
    if spans.iter().all(|s| s.2 == Tick::ZERO) && shift == Tick::ZERO {
        return;
    }
    let last = spans.iter().map(|s| s.1).max().unwrap_or_default();
    // one clip's retiming: the times before it stay, the times after it move with its end until
    // the last clip of the group ends, and with the later clips after that. `end`: `t` ends a
    // caption, so a caption that ends with a clip ends with its new end.
    let own = |&(s, e, d): &(Tick, Tick, Tick), t: Tick, end: bool| {
        if t < s || (end && t == s) {
            t
        } else if t < e || (end && t == e) {
            let old_len = (e - s).0 as i128;
            s + Tick(((t - s).0 as i128 * (old_len + d.0 as i128) / old_len) as i64)
        } else if t < last || (end && t == last) {
            t + d
        } else {
            t + shift
        }
    };
    // each retiming is monotonic (`shift` is the largest change), and so are their largest and
    // smallest: the captions keep their order, do not overlap, and do not depend on the order of
    // the group. A group that got longer takes the time that moves furthest out, one that got
    // shorter the one that moves furthest in.
    let map = |t: Tick, end: bool| {
        let all = spans.iter().map(|sp| own(sp, t, end));
        if shift > Tick::ZERO { all.max() } else { all.min() }.unwrap_or(t)
    };
    for ct in seq.caption_tracks.iter_mut().filter(|c| !c.locked && c.sync_lock) {
        for c in &mut ct.captions {
            let (ns, ne) = (map(c.start, false), map(c.end(), true));
            c.start = ns;
            c.duration = ne - ns;
        }
        // a caption retimed to less than one tick at an extreme speed has nothing left to show
        ct.captions.retain(|c| c.duration > Tick::ZERO);
        ct.sort();
    }
}

/// The delta of a ripple trim on the frames: cut toward zero to whole frames when it trims a
/// picture (`picture`) or moves one, or a caption. A picture moves when it starts at or after the
/// shift origin of its track (`rippling`), or reaches past it and is linked to a clip that shifts
/// (`links`); a caption when it ends after `cut`. Sound alone keeps the delta as it is.
fn ripple_on_frames(seq: &Sequence, rippling: &[(TrackId, Tick)], links: &[u64], cut: Tick, picture: bool, d: Tick) -> Tick {
    let frame = seq.settings.frame_rate.frame_duration();
    if frame <= Tick::ZERO {
        return d;
    }
    let moves_picture = || {
        rippling.iter().any(|&(tid, from)| {
            let follows = |i: &TrackItem| i.end() > from && i.link.is_some_and(|l| links.contains(&l));
            seq.track(tid).is_some_and(|t| t.kind != TrackKind::Audio && t.items.iter().any(|i| i.start >= from || follows(i)))
        })
    };
    let moves_caption = || seq.caption_tracks.iter().filter(|c| !c.locked && c.sync_lock).any(|c| c.captions.iter().any(|x| x.end() > cut));
    if picture || moves_picture() || moves_caption() { Tick(d.0 / frame.0 * frame.0) } else { d }
}

/// Trim one edge of an item (Selection-tool edge drag = Regular; Ripple tool = Ripple).
/// Linked partners should be trimmed by the caller with the same delta.
pub fn trim(seq: &mut Sequence, clip: ClipId, edge: Edge, mode: TrimMode, delta: Tick, ctx: &mut EditCtx) -> Result<Tick> {
    unlocked_track(seq, clip)?;
    let mut d = clamp_trim(seq, clip, edge, mode, delta, ctx)?;
    let (tid, it) = seq.find_item(clip).ok_or(EditError::NoItem(clip))?;
    let old_end = it.end();
    let old_start = it.start;
    let own_link = it.link;
    if mode == TrimMode::Ripple {
        let (from, cut) = if edge == Edge::In { (old_start + Tick(1), old_start) } else { (old_end, old_end) };
        let rippling: Vec<(TrackId, Tick)> = seq.all_tracks().filter(|t| !t.locked && (t.id == tid || t.sync_lock)).map(|t| (t.id, from)).collect();
        let picture = seq.track(tid).is_some_and(|t| t.kind != TrackKind::Audio);
        d = ripple_on_frames(seq, &rippling, &[], cut, picture, d);
    }
    if d == Tick::ZERO {
        return Ok(d);
    }
    let mut work = seq.clone();
    if mode == TrimMode::Overwrite {
        let frame = work.settings.frame_rate.frame_duration();
        let track = track_mut(&mut work, tid)?;
        if let Some(at) = track.items.iter().position(|i| i.id == clip) {
            overwrite_trim_at(track, at, edge, d, frame);
        }
        work.check().map_err(EditError::Other)?;
        *seq = work;
        return Ok(d);
    }
    {
        let (_, it) = work.find_item_mut(clip).ok_or(EditError::NoItem(clip))?;
        move_edge(it, edge, d, mode == TrimMode::Regular);
        if mode == TrimMode::InPlace && edge == Edge::Out {
            // the clip's end stays: what the tail gains or loses, the start loses or gains
            it.start -= d;
        }
    }
    if mode == TrimMode::Ripple {
        let (at, shift) = match edge {
            Edge::In => (old_start + Tick(1), -d),
            Edge::Out => (old_end, d),
        };
        for tr in work.all_tracks_mut() {
            if tr.locked {
                continue;
            }
            if tr.id == tid || tr.sync_lock {
                // the stretch that closes: a shorter head takes it from just after the cut, a
                // shorter tail from just before it
                let closing = if edge == Edge::In { TimeRange::new(old_start, -shift) } else { TimeRange::new(at + shift, -shift) };
                // (the clip's own linked partners are the caller's to trim or leave)
                let in_the_way = tr.items.iter().any(|i| i.range().overlaps(&closing) && (own_link.is_none() || i.link != own_link));
                if tr.id != tid && shift < Tick::ZERO && in_the_way {
                    return Err(EditError::SyncLockConflict(track_label(seq, tr.id)));
                }
                let from = if edge == Edge::In { old_start + Tick(1) } else { old_end };
                for i in &mut tr.items {
                    if i.id != clip && i.start >= from {
                        i.start += shift;
                    }
                }
                tr.sort();
            }
        }
        captions_follow_ripple(&mut work, edge, if edge == Edge::In { old_start } else { old_end }, shift, ctx);
        transitions_follow_cuts(seq, &mut work);
    } else {
        let frame = work.settings.frame_rate.frame_duration();
        if let Ok(track) = track_mut(&mut work, tid) {
            fades_follow_edges(track, clip);
            transitions_stay_within_clips(track, clip, frame);
        }
    }
    work.check().map_err(EditError::Other)?;
    *seq = work;
    Ok(d)
}

/// Moves `edge` of the clip at `at` of `track` by `d` as [`TrimMode::Overwrite`] does: a clip it covers whole goes, one
/// covered in part gives that part up from its near edge and stays the same clip, with its link and its selection. It
/// changes nothing outside `track`, so that a trim of many clips needs no copy of the sequence for each. The caller has
/// clamped `d` ([`clamp_trim_at`]), has looked at the lock, and runs `Sequence::check` when all are done.
pub fn overwrite_trim_at(track: &mut Track, at: usize, edge: Edge, d: Tick, frame: Tick) {
    let Some(it) = track.items.get(at).filter(|_| d != Tick::ZERO) else { return };
    let (clip, range) = (it.id, it.range());
    // a shorter clip covers nothing: it leaves the others as a regular trim does
    let covered = match edge {
        Edge::In => TimeRange::new(range.start + d, (-d).max(Tick::ZERO)),
        Edge::Out => TimeRange::new(range.end(), d.max(Tick::ZERO)),
    };
    // the clips under it lie next to the trimmed one in the track's order
    let mut under = match edge {
        _ if covered.is_empty() => at..at,
        Edge::In => at - track.items[..at].iter().rev().take_while(|i| i.end() > covered.start).count()..at,
        Edge::Out => at + 1..at + 1 + track.items[at + 1..].iter().take_while(|i| i.start < covered.end()).count(),
    };
    // only the transitions on these clips can change
    let changed: HashSet<ClipId> = track.items[under.clone()].iter().map(|i| i.id).chain([clip]).collect();
    let before: HashMap<TransitionId, Footing> = track
        .transitions
        .iter()
        .filter(|tr| [tr.from, tr.to].into_iter().flatten().any(|c| changed.contains(&c)))
        .map(|tr| (tr.id, Footing::of(track, tr)))
        .collect();
    move_edge(&mut track.items[at], edge, d, true);
    if !covered.is_empty() {
        // The furthest of them may be covered in part. Less than a frame of it is no clip, and no later trim could work
        // on it.
        let furthest = match edge {
            Edge::In => under.start,
            Edge::Out => under.end.saturating_sub(1),
        };
        let mut cut = None;
        if let Some(i) = track.items.get_mut(furthest).filter(|_| !under.is_empty()) {
            let kept = match edge {
                Edge::In => covered.start - i.start,
                Edge::Out => i.end() - covered.end(),
            };
            if kept > Tick::ZERO && kept >= frame {
                match edge {
                    Edge::In => move_edge(i, Edge::Out, covered.start - i.end(), true),
                    Edge::Out => move_edge(i, Edge::In, covered.end() - i.start, true),
                }
                cut = Some(i.id);
                match edge {
                    Edge::In => under.start += 1,
                    Edge::Out => under.end -= 1,
                }
            }
        }
        track.items.drain(under);
        let stays: HashSet<TransitionId> = track
            .transitions
            .iter()
            .filter(|tr| !before.contains_key(&tr.id) || !orphan(tr, |c| track.item(c).map(TrackItem::range)))
            .map(|tr| tr.id)
            .collect();
        track.transitions.retain(|tr| stays.contains(&tr.id));
        if let Some(id) = cut {
            fades_follow_edges(track, id);
            transitions_stay_within_clips(track, id, frame);
        }
        follow_cuts(track, |tr| before.get(&tr.id).copied(), frame);
    }
    fades_follow_edges(track, clip);
    transitions_stay_within_clips(track, clip, frame);
}

/// Ripple-trim one edge of a group of linked items (e.g. a clip and its audio partners) as a single
/// edit: every member's edge moves by the same delta, later material on the members' tracks and on
/// sync-locked tracks shifts by the change, and so does a clip that starts before the cut, reaches
/// past it and is linked to a clip that shifts (a split edit). The edit is refused when it would
/// overwrite material on a sync-locked track, or when such a linked clip has no room to follow.
pub fn ripple_trim_group(seq: &mut Sequence, clips: &[ClipId], edge: Edge, delta: Tick, ctx: &mut EditCtx) -> Result<Tick> {
    let Some(&first) = clips.first() else { return Ok(Tick::ZERO) };
    for c in clips {
        unlocked_track(seq, *c)?;
    }
    let mut d = delta;
    for c in clips {
        let x = clamp_trim(seq, *c, edge, TrimMode::Ripple, d, ctx)?;
        if x.abs() < d.abs() {
            d = x;
        }
    }
    // track → shift origin for the members on it
    let mut origins: Vec<(TrackId, Tick)> = Vec::new();
    for c in clips {
        let (tid, it) = seq.find_item(*c).ok_or(EditError::NoItem(*c))?;
        let from = match edge {
            Edge::In => it.start + Tick(1),
            Edge::Out => it.end(),
        };
        if !origins.iter().any(|(t, _)| *t == tid) {
            origins.push((tid, from));
        }
    }
    // a shorter or longer head: the cut is the latest member's start (a sound that leads its picture
    // starts earlier), whichever member was grabbed
    let main_from = if edge == Edge::In {
        origins.iter().map(|o| o.1).max().unwrap_or_default()
    } else {
        let (tid, _) = seq.find_item(first).ok_or(EditError::NoItem(first))?;
        origins.iter().find(|(t, _)| *t == tid).map(|o| o.1).unwrap_or_default()
    };
    // where the shift starts on each track that ripples: the members' tracks and the sync-locked ones
    let rippling: Vec<(TrackId, Tick, bool)> = seq
        .all_tracks()
        .filter(|tr| !tr.locked)
        .filter_map(|tr| match origins.iter().find(|(t, _)| *t == tr.id) {
            Some(o) => Some((tr.id, o.1, true)),
            None => tr.sync_lock.then_some((tr.id, main_from, false)),
        })
        .collect();
    // A split edit: the linked partner of a later clip can start before the shift does and reach
    // past it (its sound leads the cut). It follows the clip it is linked to, or the two would
    // drift apart.
    // (the trimmed clips' own partners are trimmed, or left alone, by the caller: they never follow)
    let own_links: Vec<u64> = clips.iter().filter_map(|c| seq.find_item(*c).and_then(|(_, i)| i.link)).collect();
    let mut shifting_links: Vec<u64> = Vec::new();
    for (tid, from, _) in &rippling {
        let Some(tr) = seq.track(*tid) else { continue };
        let later = tr.items.iter().filter(|i| !clips.contains(&i.id) && i.start >= *from);
        shifting_links.extend(later.filter_map(|i| i.link).filter(|l| !own_links.contains(l)));
    }
    // the delta stays on the frames when the ripple trims or moves a picture or a caption
    let picture = clips.iter().any(|c| seq.find_item(*c).and_then(|(t, _)| seq.track(t)).is_some_and(|t| t.kind != TrackKind::Audio));
    let starts: Vec<(TrackId, Tick)> = rippling.iter().map(|r| (r.0, r.1)).collect();
    let cut = if edge == Edge::In { main_from - Tick(1) } else { main_from };
    d = ripple_on_frames(seq, &starts, &shifting_links, cut, picture, d);
    if d == Tick::ZERO {
        return Ok(d);
    }
    let shift = if edge == Edge::In { -d } else { d };
    let mut work = seq.clone();
    for c in clips {
        let (_, it) = work.find_item_mut(*c).ok_or(EditError::NoItem(*c))?;
        move_edge(it, edge, d, false);
    }
    // every linked clip: its link, and where it is and ends
    let linked: Vec<(u64, ClipId, Tick)> = work.all_tracks().flat_map(|tr| tr.items.iter().filter_map(|i| i.link.map(|l| (l, i.id, i.end())))).collect();
    for (tid, from, member) in rippling {
        let Some(tr) = work.track_mut(tid) else { continue };
        let follows = |i: &TrackItem| i.start < from && i.end() > from && i.link.is_some_and(|l| shifting_links.contains(&l));
        // An L cut: the sound of a clip that ends at the cut runs on into the shortened head. That clip
        // stays put, so its sound stays with it and the L cut still ends where it did. (Unlinked material
        // across the cut, a music bed, still refuses, and so does a linked clip whose partner reaches past
        // the cut.)
        let stays = |i: &TrackItem| {
            let cut = from - Tick(1);
            let mut partners = linked.iter().filter(|p| Some(p.0) == i.link && p.1 != i.id).peekable();
            edge == Edge::In && i.start < cut && i.link.is_some_and(|l| !own_links.contains(&l)) && partners.peek().is_some() && partners.all(|p| p.2 <= cut)
        };
        if !member && shift < Tick::ZERO {
            // a shorter head closes the stretch just after the cut, a shorter tail the one before it
            let closing = if edge == Edge::In { TimeRange::new(from - Tick(1), -shift) } else { TimeRange::new(from + shift, -shift) };
            let own = |i: &TrackItem| i.link.is_some_and(|l| own_links.contains(&l));
            if tr.items.iter().any(|i| i.range().overlaps(&closing) && !follows(i) && !own(i) && !stays(i)) {
                return Err(EditError::SyncLockConflict(track_label(seq, tid)));
            }
        }
        let followers: Vec<ClipId> = tr.items.iter().filter(|i| !clips.contains(&i.id) && follows(i)).map(|i| i.id).collect();
        for i in &mut tr.items {
            if !clips.contains(&i.id) && (i.start >= from || followers.contains(&i.id)) {
                i.start += shift;
            }
        }
        tr.sort();
        // a transition into a follower from a clip that stayed behind no longer sits on a cut
        let ends: Vec<(ClipId, Tick)> = tr.items.iter().map(|i| (i.id, i.end())).collect();
        let starts: Vec<(ClipId, Tick)> = tr.items.iter().map(|i| (i.id, i.start)).collect();
        tr.transitions.retain(|t| match (t.from, t.to) {
            (Some(a), Some(b)) if followers.contains(&b) => ends.iter().find(|e| e.0 == a).map(|e| e.1) == starts.iter().find(|x| x.0 == b).map(|x| x.1),
            _ => true,
        });
        // a follower with no room (a clip in its way, or the sequence start) blocks the edit
        if tr.items.first().is_some_and(|i| i.start < Tick::ZERO) || tr.items.windows(2).any(|w| w[0].end() > w[1].start) {
            return Err(EditError::SyncLockConflict(track_label(seq, tr.id)));
        }
    }
    captions_follow_ripple(&mut work, edge, cut, shift, ctx);
    transitions_follow_cuts(seq, &mut work);
    work.check().map_err(EditError::Other)?;
    *seq = work;
    Ok(d)
}

/// The delta [`roll`] moves the cut between `l` and `r` by for `delta`; `on_cut` are the transitions on that cut.
pub fn roll_limit<'a>(l: &TrackItem, r: &TrackItem, on_cut: impl IntoIterator<Item = &'a Transition>, delta: Tick, ctx: &EditCtx) -> Result<Tick> {
    if l.end() != r.start {
        return Err(EditError::Other("items are not adjacent".into()));
    }
    let mut d = delta;
    // left out-point limits
    d = d.max(-(l.duration - ctx.min_duration)).min(r.duration - ctx.min_duration);
    // a transition on this cut moves with it and stays within the two clips
    for x in on_cut {
        d = d.max((l.start - x.start).min(Tick::ZERO)).min((r.end() - x.end()).max(Tick::ZERO));
    }
    // a reversed clip consumes media from the opposite end, so its media limit is the other one
    if l.reverse {
        d = d.min(Tick((head(ctx, l).0 as f64 / l.speed.abs()).floor() as i64));
    } else if let Some(m) = media_len(ctx, l) {
        d = d.min(Tick(((m - l.source_out()).0 as f64 / l.speed.abs()).floor() as i64));
    }
    if r.reverse {
        if let Some(m) = media_len(ctx, r) {
            d = d.max(-Tick(((m - r.source_out()).0 as f64 / r.speed.abs()).floor() as i64));
        }
    } else {
        d = d.max(-Tick((head(ctx, r).0 as f64 / r.speed.abs()).floor() as i64));
    }
    Ok(d)
}

/// Rolling edit between two adjacent items on one track: moves the cut by `delta`.
pub fn roll(seq: &mut Sequence, left: ClipId, right: ClipId, delta: Tick, ctx: &mut EditCtx) -> Result<Tick> {
    unlocked_track(seq, left)?;
    unlocked_track(seq, right)?;
    let (_, l) = seq.find_item(left).ok_or(EditError::NoItem(left))?;
    let (_, r) = seq.find_item(right).ok_or(EditError::NoItem(right))?;
    let on_cut = seq.all_tracks().flat_map(|t| &t.transitions).filter(|x| x.from == Some(left) && x.to == Some(right));
    let d = roll_limit(l, r, on_cut, delta, ctx)?;
    if d == Tick::ZERO {
        return Ok(d);
    }
    let (ls, rs) = (l.speed.abs(), r.speed.abs());
    let before = seq.clone();
    {
        let (_, l) = seq.find_item_mut(left).ok_or(EditError::NoItem(left))?;
        if l.reverse {
            l.source_in -= src_of(d, ls);
        }
        l.duration += d;
    }
    {
        let (_, r) = seq.find_item_mut(right).ok_or(EditError::NoItem(right))?;
        r.start += d;
        r.duration -= d;
        if !r.reverse {
            r.source_in += src_of(d, rs);
        }
    }
    transitions_follow_cuts(&before, seq);
    Ok(d)
}

/// Slip: change which part of the media an item shows without moving it.
pub fn slip(seq: &mut Sequence, clip: ClipId, delta_media: Tick, ctx: &mut EditCtx) -> Result<Tick> {
    unlocked_track(seq, clip)?;
    let (_, it) = seq.find_item(clip).ok_or(EditError::NoItem(clip))?;
    let used = src_of(it.duration, it.speed);
    let max_in = media_len(ctx, it).map(|m| m - used).unwrap_or(Tick::MAX);
    let lo = if (ctx.media_duration)(it.item).is_none() || it.frame_hold.is_some() {
        // media with no length has no set time, therefore no floor either, and a frame hold
        // shows its held frame wherever it is slipped to.
        // its source_in can already be below 0 from a left extension (#3367).
        Tick::MIN
    } else {
        (ctx.media_start)(it.item)
    };
    let new_in = (it.source_in + delta_media).clamp(lo, max_in.max(lo));
    let d = new_in - it.source_in;
    let (_, it) = seq.find_item_mut(clip).ok_or(EditError::NoItem(clip))?;
    it.source_in = new_in;
    Ok(d)
}

/// Slide: move an item between its neighbours, trimming them to keep the gapless span.
pub fn slide(seq: &mut Sequence, clip: ClipId, delta: Tick, ctx: &mut EditCtx) -> Result<Tick> {
    unlocked_track(seq, clip)?;
    let (tid, it) = seq.find_item(clip).ok_or(EditError::NoItem(clip))?;
    let it = it.clone();
    let tr = seq.track(tid).ok_or(EditError::NoTrack(tid))?;
    let idx = tr.items.iter().position(|i| i.id == clip).ok_or(EditError::NoItem(clip))?;
    let prev = idx.checked_sub(1).map(|i| tr.items[i].clone()).filter(|p| p.end() == it.start);
    let next = tr.items.get(idx + 1).cloned().filter(|n| n.start == it.end());
    let mut d = delta;
    if let Some(p) = &prev {
        d = d.max(-(p.duration - ctx.min_duration));
        if p.reverse {
            // a reversed neighbour grows by pulling earlier media in front of its source In
            d = d.min(Tick((head(ctx, p).0 as f64 / p.speed.abs()).floor() as i64));
        } else if let Some(m) = media_len(ctx, p) {
            d = d.min(Tick(((m - p.source_out()).0 as f64 / p.speed.abs()).floor() as i64));
        }
    } else {
        d = d.max(-(it.start - neighbours(tr, clip).0));
    }
    if let Some(n) = &next {
        d = d.min(n.duration - ctx.min_duration);
        if n.reverse {
            // a reversed neighbour grows leftwards by pulling later media behind its source Out
            if let Some(m) = media_len(ctx, n) {
                d = d.max(-Tick(((m - n.source_out()).0 as f64 / n.speed.abs()).floor() as i64));
            }
        } else {
            d = d.max(-Tick((head(ctx, n).0 as f64 / n.speed.abs()).floor() as i64));
        }
    } else {
        d = d.min(neighbours(tr, clip).1 - it.end());
    }
    if d == Tick::ZERO {
        return Ok(d);
    }
    let before = seq.clone();
    let t = seq.track_mut(tid).ok_or(EditError::NoTrack(tid))?;
    if let Some(p) = prev {
        let pi = t.item_mut(p.id).ok_or(EditError::NoItem(p.id))?;
        pi.duration += d;
        if p.reverse {
            pi.source_in -= src_of(d, p.speed);
        }
    }
    if let Some(n) = next {
        let ni = t.item_mut(n.id).ok_or(EditError::NoItem(n.id))?;
        ni.start += d;
        ni.duration -= d;
        if !n.reverse {
            ni.source_in += src_of(d, n.speed);
        }
    }
    let me = t.item_mut(clip).ok_or(EditError::NoItem(clip))?;
    me.start += d;
    transitions_follow_cuts(&before, seq);
    Ok(d)
}

/// Slide several items (a linked picture/sound pair, a selection) by one common delta: the most
/// restrictive item's neighbour limit clamps them all, so their relative timing is kept. With a
/// picture among them the delta is whole frames. Returns the delta applied.
pub fn slide_items(seq: &mut Sequence, clips: &[ClipId], delta: Tick, ctx: &mut EditCtx) -> Result<Tick> {
    let mut d = delta;
    for c in clips {
        let x = slide(&mut seq.clone(), *c, d, ctx)?;
        if x.0.signum() != d.0.signum() {
            d = Tick::ZERO;
        } else if x.abs() < d.abs() {
            d = x;
        }
    }
    // A picture in the group stands on frames: a delta asked between two frames, or a partner's limit between two
    // frames (sound trimmed apart with Alt), stops the whole group on the frame inside it, so the picture and the
    // neighbours' cuts stay on the grid.
    if let Some(at) = picture_start(seq, clips) {
        let rate = seq.settings.frame_rate;
        d = whole_frames_from(rate, at, d);
        // the limits above are in ticks from the picture's start: at a rate whose frames are not whole ticks, an edge
        // that lands as many frames on can need a tick past one, and then the group stops a frame sooner, as many
        // times as it takes (a slide whose frames are whole ticks needs no tick, so it ends within that many frames)
        loop {
            if d == Tick::ZERO {
                return Ok(d);
            }
            // a clip whose limit does not shrink with the delta (an Out already past its media) would move by another
            // amount: then nothing moves, so the group keeps its sync
            for c in clips {
                if slide(&mut seq.clone(), *c, d, ctx)? != d {
                    return Ok(Tick::ZERO);
                }
            }
            let mut work = seq.clone();
            if slide_on_frames(&mut work, clips, at, d, ctx)? {
                *seq = work;
                return Ok(d);
            }
            let sooner = whole_frames_from(rate, at, d - Tick(d.0.signum()));
            if sooner.abs() >= d.abs() {
                return Ok(Tick::ZERO);
            }
            d = sooner;
        }
    }
    if d != Tick::ZERO {
        for c in clips {
            slide(seq, *c, d, ctx)?;
        }
    }
    Ok(d)
}

/// Slides `clips` by `d`, whole frames from the picture's start `at`, then lands every picture edge that stood on a
/// frame (and every edge of the group on the same tick, linked sound) as many frames on. At a rate whose frames are
/// not whole ticks one delta in ticks can end a picture a tick off a frame: that edge's cut then moves the tick on.
/// False when a clip or an edge cannot move that far.
fn slide_on_frames(seq: &mut Sequence, clips: &[ClipId], at: Tick, d: Tick, ctx: &mut EditCtx) -> Result<bool> {
    let rate = seq.settings.frame_rate;
    let edges: Vec<(ClipId, Tick, Tick, bool)> = clips
        .iter()
        .filter_map(|c| seq.find_item(*c).map(|(t, it)| (*c, it.start, it.end(), seq.track(t).is_some_and(|t| t.kind != TrackKind::Audio))))
        .collect();
    let on_frames: Vec<Tick> = edges.iter().filter(|e| e.3).flat_map(|e| [e.1, e.2]).filter(|&e| rate.snap(e) == e).collect();
    for c in clips {
        if slide(seq, *c, d, ctx)? != d {
            return Ok(false);
        }
    }
    // a picture start between two frames moves by frame lengths: its edges were not on the grid
    if rate.snap(at) != at {
        return Ok(true);
    }
    let frames = rate.frame_at(Tick(at.0.saturating_add(d.0))).saturating_sub(rate.frame_at(at));
    for (c, start, end, _) in edges {
        for (edge, was) in [(Edge::In, start), (Edge::Out, end)] {
            if on_frames.contains(&was) && !land_edge(seq, c, edge, rate.tick_of(rate.frame_at(was).saturating_add(frames)), ctx)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Moves `edge` of `clip` to `to`: the cut with the clip next to it rolls, an edge with no clip next to it trims into
/// the gap. False when it cannot get there.
fn land_edge(seq: &mut Sequence, clip: ClipId, edge: Edge, to: Tick, ctx: &mut EditCtx) -> Result<bool> {
    let (tid, it) = seq.find_item(clip).ok_or(EditError::NoItem(clip))?;
    let now = if edge == Edge::In { it.start } else { it.end() };
    let r = to - now;
    if r == Tick::ZERO {
        return Ok(true);
    }
    let tr = seq.track(tid).ok_or(EditError::NoTrack(tid))?;
    let touching = tr.items.iter().find(|n| n.id != clip && if edge == Edge::In { n.end() == now } else { n.start == now }).map(|n| n.id);
    let moved = match (edge, touching) {
        (Edge::In, Some(prev)) => roll(seq, prev, clip, r, ctx)?,
        (Edge::Out, Some(next)) => roll(seq, clip, next, r, ctx)?,
        (_, None) => trim(seq, clip, edge, TrimMode::Regular, r, ctx)?,
    };
    Ok(moved == r)
}

/// Where the first clip of `clips` that is not sound starts: the edge a slide of the group counts its frames from.
pub fn picture_start(seq: &Sequence, clips: &[ClipId]) -> Option<Tick> {
    clips.iter().find_map(|c| seq.find_item(*c).filter(|(t, _)| seq.track(*t).is_some_and(|t| t.kind != TrackKind::Audio)).map(|(_, it)| it.start))
}

/// A request of `frames` frames as a delta for an edge at `at`: from an edge that stands on a frame, the way to the
/// frame that many frames away. At a rate whose frames are not whole ticks, `rate.tick_of(frames)` can be a tick short
/// of that way, and [`whole_frames_from`] would then cut it to one frame less (to none for one frame back). From an
/// edge between two frames, or with no edge, `frames` frame lengths.
pub fn frames_from(rate: FrameRate, at: Option<Tick>, frames: i64) -> Tick {
    match at.filter(|&a| rate.snap(a) == a) {
        Some(a) => Tick(rate.tick_of(rate.frame_at(a).saturating_add(frames)).0.saturating_sub(a.0)),
        None => rate.tick_of(frames),
    }
}

/// `delta` cut toward zero to whole frames of `rate`, counted from `at`: an edge at `at` that stands on a frame lands on
/// a frame, also at a rate whose frames are not whole ticks (there a frame length rounded to ticks, added to a frame,
/// can end a tick off the next one). An edge between two frames moves by whole frame lengths.
pub fn whole_frames_from(rate: FrameRate, at: Tick, delta: Tick) -> Tick {
    if rate.snap(at) == at {
        let to = at.0.saturating_add(delta.0);
        // the frame furthest from `at` inside the delta: at or before `to` going later, at or after it going earlier
        let f = if delta.0 >= 0 { rate.frame_at(Tick(to)) } else { rate.frame_at(Tick(to.saturating_sub(1))).saturating_add(1) };
        return Tick(rate.tick_of(f).0.saturating_sub(at.0));
    }
    if delta.0 < 0 { -rate.snap(Tick(delta.0.saturating_neg())) } else { rate.snap(delta) }
}

/// How far `clip` can rate-stretch on `edge` without overlapping a neighbour or going shorter than
/// one frame. Linked partners use this so they all take the tightest room.
pub fn clamp_rate_stretch(seq: &Sequence, clip: ClipId, edge: Edge, delta: Tick, ctx: &EditCtx) -> Result<Tick> {
    let (tid, it) = seq.find_item(clip).ok_or(EditError::NoItem(clip))?;
    let tr = seq.track(tid).ok_or(EditError::NoTrack(tid))?;
    let (prev_end, next_start) = neighbours(tr, clip);
    Ok(match edge {
        Edge::Out => delta.clamp(-(it.duration - ctx.min_duration), next_start - it.end()),
        Edge::In => delta.clamp(-(it.start - prev_end), it.duration - ctx.min_duration),
    })
}

/// Rate stretch: change an item's duration by dragging an edge, adjusting speed to keep the same media.
pub fn rate_stretch(seq: &mut Sequence, clip: ClipId, edge: Edge, delta: Tick, ctx: &mut EditCtx) -> Result<f64> {
    rate_stretch_items(seq, &[clip], edge, delta, ctx)
}

/// Rate stretch a clip and its linked partners as one edit: the tightest neighbour on any member
/// clamps them all, so they keep one speed. A neighbour on the sound track cannot leave the picture
/// stretching further (and the pair still linked at different rates).
pub fn rate_stretch_items(seq: &mut Sequence, clips: &[ClipId], edge: Edge, delta: Tick, ctx: &mut EditCtx) -> Result<f64> {
    // clips on locked tracks are left as they are; with every clip locked the edit is refused
    let mut open = Vec::with_capacity(clips.len());
    for &c in clips {
        match unlocked_track(seq, c) {
            Ok(_) => open.push(c),
            Err(EditError::Locked) => {}
            Err(e) => return Err(e),
        }
    }
    if open.is_empty() {
        return Err(EditError::Locked);
    }
    let clips = open.as_slice();
    let mut d = delta;
    for c in clips {
        let x = clamp_rate_stretch(seq, *c, edge, d, ctx)?;
        if x.0.signum() != d.0.signum() {
            d = Tick::ZERO;
        } else if x.0.saturating_abs() < d.0.saturating_abs() {
            d = x;
        }
    }
    // The first picture (else the first clip) leads: its edge moves by the delta, and every member takes its speed, so
    // a pair whose sound was trimmed apart (Alt) to another length keeps one speed and stays in sync.
    let is_picture = |c: &ClipId| seq.find_item(*c).and_then(|(t, _)| seq.track(t)).is_some_and(|t| t.kind != TrackKind::Audio);
    let picture = clips.iter().any(is_picture);
    let lead_id = clips.iter().copied().find(is_picture).or_else(|| clips.first().copied()).ok_or(EditError::Nothing)?;
    // a picture's edges stand on frames: the stretch moves them by whole frames, toward zero so it stays inside the
    // limits, onto the frame boundaries `tick_of` gives (also at a rate whose frame is no whole number of ticks). The
    // lead's edge, and the edge of every other picture that moves with it (the same media and length), are checked.
    let frame = seq.settings.frame_rate.frame_duration();
    let lead = stretch_member(seq, lead_id)?;
    let mut edges = Vec::new();
    if picture && frame > Tick::ZERO {
        for c in std::iter::once(lead_id).chain(clips.iter().copied().filter(|c| *c != lead_id && is_picture(c))) {
            let m = stretch_member(seq, c)?;
            let (_, it) = seq.find_item(c).ok_or(EditError::NoItem(c))?;
            if m.src == lead.src && m.dur == lead.dur {
                edges.push(if edge == Edge::In { it.start } else { it.end() });
            }
        }
    }
    let rate = seq.settings.frame_rate;
    let d = fit_stretch(seq, clips, lead, edge, frames_toward_zero(rate, &edges, d), (rate, &edges), ctx)?;
    if d == Tick::ZERO {
        // Recomputing from rounded source ticks can change the rate without moving either edge.
        return seq.find_item(lead_id).map(|(_, it)| it.speed.abs()).ok_or(EditError::NoItem(lead_id));
    }
    let lead_len = stretched(edge, lead.dur, d);
    let speed = lead.src.0 as f64 / lead_len.0 as f64;
    for &c in clips {
        let len = if c == lead_id { lead_len } else { partner_len(lead, lead_len, stretch_member(seq, c)?, edge, d) };
        let (tid, it) = seq.find_item_mut(c).ok_or(EditError::NoItem(c))?;
        if edge == Edge::In {
            it.start = it.end() - len;
        }
        it.duration = len;
        it.speed = speed;
        // the clip's fades stay on its edges and a transition with a neighbour stays within the two, as a regular trim
        // and a speed change leave them (Nick, 2026-12-16: they stayed where they were)
        let track = seq.track_mut(tid).ok_or(EditError::NoTrack(tid))?;
        fades_follow_edges(track, c);
        transitions_stay_within_clips(track, c, frame);
    }
    Ok(speed)
}

#[cfg(test)]
thread_local! {
    /// The stretches `rate_stretch_group` has tried on this thread: a test compares how the count grows with the request.
    static GROUP_STRETCH_TRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Rate stretch of several clips at once (the Rate Stretch tool with Shift on a selection): `lead`'s edge moves by
/// `delta`, and every clip of `clips` takes the same factor on its own length and speed while keeping its own fixed end:
/// its start for an Out edge, its end for an In edge. No clip is carried to another place, so a clip that was clear of
/// the others stays clear of them. Sound linked to a picture of the group takes that picture's speed, and the length its
/// media has at it. With a picture in the group the pictures' moved edges land on frames, and a `delta` of no whole
/// frame changes nothing. The stretch stops where a clip would reach a clip it does not hold or another clip of the
/// group on its track, before the sequence start, or where a clip would get shorter than `ctx.min_duration`; clips that
/// touch cannot be made longer together. Returns `lead`'s new speed.
pub fn rate_stretch_group(seq: &mut Sequence, clips: &[ClipId], lead: ClipId, edge: Edge, delta: Tick, ctx: &mut EditCtx) -> Result<f64> {
    let mut open = Vec::with_capacity(clips.len());
    for &c in clips {
        match unlocked_track(seq, c) {
            Ok(_) => open.push(c),
            Err(EditError::Locked) => {}
            Err(e) => return Err(e),
        }
    }
    if !open.contains(&lead) {
        return Err(if seq.find_item(lead).is_some() { EditError::Locked } else { EditError::NoItem(lead) });
    }
    let items: Vec<(ClipId, TrackId, Tick, Tick, f64)> =
        open.iter().filter_map(|&c| seq.find_item(c).map(|(t, it)| (c, t, it.start, it.end(), it.speed))).collect();
    let (_, _, lead_start, lead_end, lead_speed) = items.iter().copied().find(|m| m.0 == lead).ok_or(EditError::NoItem(lead))?;
    if lead_end <= lead_start {
        return Ok(lead_speed);
    }
    let picture = items.iter().any(|m| seq.track(m.1).is_some_and(|t| t.kind != TrackKind::Audio));
    let rate = seq.settings.frame_rate;
    let grid = picture && rate.frame_duration() > Tick::ZERO;
    // the factor is the dragged clip's new length over its old one, so its edge moves by `delta` and every other clip
    // is as many times longer or shorter as it is
    let lead_len = lead_end - lead_start;
    // each clip's room on its track: from the end of the nearest clip before it the group does not hold (or the sequence
    // start) to the start of the nearest such clip after it, so no clip is carried past one it does not hold
    let room: Vec<(Tick, Option<Tick>)> = items
        .iter()
        .map(|m| {
            let others = || seq.track(m.1).into_iter().flat_map(|tr| &tr.items).filter(|o| !open.contains(&o.id));
            let from = others().filter(|o| o.end() <= m.2).map(TrackItem::end).max().unwrap_or(Tick::ZERO).max(Tick::ZERO);
            let to = others().filter(|o| o.start >= m.3).map(|o| o.start).min();
            (from, to)
        })
        .collect();
    // Sound linked to a picture of the group takes that picture's speed, so a pair whose sound was trimmed apart (Alt)
    // stays one speed: for each such member, where its picture is in `items`, and the media the two use.
    let on_sound = |m: &(ClipId, TrackId, Tick, Tick, f64)| seq.track(m.1).is_some_and(|t| t.kind == TrackKind::Audio);
    let link_and_media = |m: &(ClipId, TrackId, Tick, Tick, f64)| seq.find_item(m.0).map(|(_, it)| (it.link, it.source_out() - it.source_in));
    let led: Vec<Option<(usize, Tick, Tick)>> = items
        .iter()
        .map(|m| {
            let (link, own) = link_and_media(m).filter(|_| on_sound(m))?;
            let link = link?;
            items.iter().enumerate().filter(|(_, p)| !on_sound(p)).find_map(|(at, p)| {
                let (other, media) = link_and_media(p)?;
                (other == Some(link) && own > Tick::ZERO && media > Tick::ZERO).then_some((at, own, media))
            })
        })
        .collect();
    // the new start and end of a clip of the group for a dragged clip `span` long: its length scaled, its fixed end kept,
    // a picture's moving end on the sequence's frame grid, so its edges stay on frames. Sound is as long as it scales to.
    let place = |m: &(ClipId, TrackId, Tick, Tick, f64), span: Tick| -> (Tick, Tick) {
        let len = i128::from((m.3 - m.2).0) * i128::from(span.0) / i128::from(lead_len.0);
        let len = i64::try_from(len).unwrap_or(i64::MAX);
        // the frame boundaries `tick_of` gives, also at a rate whose frame is no whole number of ticks
        let on_grid = |t: Tick| if grid && !on_sound(m) { rate.snap_nearest(t) } else { t };
        match edge {
            Edge::Out => (m.2, on_grid(Tick(m.2.0.saturating_add(len)))),
            Edge::In => (on_grid(Tick(m.3.0.saturating_sub(len))), m.3),
        }
    };
    // every clip of the group as placed: linked sound as long as its media is at its picture's new speed
    let place_all = |span: Tick| -> Vec<(ClipId, Tick, Tick)> {
        let mut moved: Vec<(ClipId, Tick, Tick)> = items
            .iter()
            .map(|m| {
                let (s, e) = place(m, span);
                (m.0, s, e)
            })
            .collect();
        for (i, (m, led)) in items.iter().zip(&led).enumerate() {
            let Some((at, own, media)) = *led else { continue };
            let Some(&(_, start, end)) = moved.get(at) else { continue };
            let media = i128::from(media.0);
            let len = (i128::from(own.0) * i128::from((end - start).0) + media / 2) / media;
            let len = i64::try_from(len).unwrap_or(i64::MAX);
            if let Some(sound) = moved.get_mut(i) {
                *sound = match edge {
                    Edge::Out => (m.0, m.2, Tick(m.2.0.saturating_add(len))),
                    Edge::In => (m.0, Tick(m.3.0.saturating_sub(len)), m.3),
                };
            }
        }
        moved
    };
    // whether the clips as placed stay inside their room and keep their order: a clip of the group does not reach the
    // next one on its track
    let clear = |moved: &[(ClipId, Tick, Tick)]| -> bool {
        let inside = moved.iter().zip(&room).all(|((_, s, e), (from, to))| *s >= *from && to.is_none_or(|to| *e <= to));
        inside
            && items.iter().enumerate().all(|(i, a)| {
                items.iter().enumerate().skip(i + 1).all(|(j, b)| {
                    if a.1 != b.1 {
                        true
                    } else if a.3 <= b.2 {
                        moved[i].2 <= moved[j].1
                    } else if b.3 <= a.2 {
                        moved[j].2 <= moved[i].1
                    } else {
                        true
                    }
                })
            })
    };
    // the dragged clip's length once its edge has moved by `d`; a script can send any `delta`
    let span_at = |d: Tick| match edge {
        Edge::Out => Tick(lead_len.0.saturating_add(d.0)),
        Edge::In => Tick(lead_len.0.saturating_sub(d.0)),
    };
    let min_duration = ctx.min_duration;
    let plan = |d: Tick| -> Option<Vec<(ClipId, Tick, Tick)>> {
        #[cfg(test)]
        GROUP_STRETCH_TRIES.with(|n| n.set(n.get() + 1));
        let span = span_at(d);
        if span <= Tick::ZERO {
            return None;
        }
        let moved = place_all(span);
        (clear(&moved) && moved.iter().all(|(_, s, e)| *e - *s >= min_duration)).then_some(moved)
    };
    // the largest stretch toward `delta` that fits. With a picture the edges round to frames, so a longer stretch can fit
    // where a shorter one does not (a short clip rounds to no frame at one length and to a frame at the next): every
    // whole frame is tried, from `delta` (or the furthest the neighbours allow) back. Without a picture nothing rounds,
    // and a halving search finds it.
    // With a picture the dragged edge moves by whole frames, from boundary to boundary, toward zero so it stays inside
    // the request; `want` counts them. Without one it counts ticks.
    let edge_at = match edge {
        Edge::Out => lead_end,
        Edge::In => lead_start,
    };
    let want = if grid {
        let moved = frames_toward_zero(rate, &[edge_at], delta);
        if moved == Tick::ZERO { 0 } else { rate.frame_at(rate.snap_nearest(edge_at + moved)) - rate.frame_at(rate.snap_nearest(edge_at)) }
    } else {
        delta.0
    };
    let toward = |k: i64| {
        let k = k.saturating_mul(want.signum());
        if grid { rate.tick_of(rate.frame_at(rate.snap_nearest(edge_at)).saturating_add(k)) - edge_at } else { Tick(k) }
    };
    let found = if grid {
        // Every time of the block moves the way the dragged edge does, and rounding to frames keeps that order, so the
        // limits ahead of the move (no clip reaches the next clip of the group or one it does not hold) hold up to
        // some stretch and not past it. A halving search finds that stretch first: the request's size alone does not
        // decide how many frames are tried.
        let ahead = |k: i64| -> bool {
            #[cfg(test)]
            GROUP_STRETCH_TRIES.with(|n| n.set(n.get() + 1));
            let d = toward(k);
            let span = span_at(d);
            span > Tick::ZERO && clear(&place_all(span))
        };
        let (mut lo, mut hi) = (0_i64, want.saturating_abs());
        while lo < hi {
            let mid = hi - (hi - lo) / 2;
            if ahead(mid) { lo = mid } else { hi = mid - 1 }
        }
        (1..=lo).rev().find_map(|k| plan(toward(k)))
    } else {
        let (mut lo, mut hi) = (0_i64, want.saturating_abs());
        if plan(toward(hi)).is_some() {
            lo = hi;
        }
        while lo < hi {
            let mid = hi - (hi - lo) / 2;
            if plan(toward(mid)).is_some() { lo = mid } else { hi = mid - 1 }
        }
        if lo == 0 { None } else { plan(toward(lo)) }
    };
    let Some(moved) = found else { return Ok(lead_speed) };
    // each clip's new speed from its new length; linked sound then takes its picture's, keeping its own direction
    let speeds: Vec<f64> = moved
        .iter()
        .zip(&items)
        .map(|((_, start, end), m)| {
            let (old, len) = (m.3 - m.2, *end - *start);
            if old > Tick::ZERO && len > Tick::ZERO { m.4 * old.0 as f64 / len.0 as f64 } else { m.4 }
        })
        .collect();
    let speeds: Vec<f64> =
        speeds.iter().zip(&led).map(|(own, led)| led.and_then(|(at, ..)| speeds.get(at)).map_or(*own, |picture| picture.abs().copysign(*own))).collect();
    let before = seq.clone();
    let mut lead_speed_now = lead_speed;
    for ((c, start, end), speed) in moved.into_iter().zip(speeds) {
        let (_, it) = seq.find_item_mut(c).ok_or(EditError::NoItem(c))?;
        let len = end - start;
        it.speed = speed;
        it.start = start;
        it.duration = len;
        if c == lead {
            lead_speed_now = it.speed;
        }
    }
    // the cuts inside the block moved: their transitions go with them
    transitions_follow_cuts(&before, seq);
    Ok(lead_speed_now)
}

/// One member of a rate stretch as it stands: the media it uses and its length.
#[derive(Clone, Copy)]
struct StretchMember {
    id: ClipId,
    src: Tick,
    dur: Tick,
}

fn stretch_member(seq: &Sequence, clip: ClipId) -> Result<StretchMember> {
    let (_, it) = seq.find_item(clip).ok_or(EditError::NoItem(clip))?;
    Ok(StretchMember { id: clip, src: it.source_out() - it.source_in, dur: it.duration })
}

/// The length a stretch by `d` on `edge` gives a clip `dur` long.
fn stretched(edge: Edge, dur: Tick, d: Tick) -> Tick {
    match edge {
        Edge::Out => dur + d,
        Edge::In => dur - d,
    }
}

/// The stretch on `edge` that makes a clip `dur` long `len` long.
fn stretch_to(edge: Edge, dur: Tick, len: Tick) -> Tick {
    match edge {
        Edge::Out => len - dur,
        Edge::In => dur - len,
    }
}

/// `d` cut toward zero so that the picture edges in `edges`, moved by it, land on frame boundaries
/// of `rate` (the boundaries `tick_of` gives). At a rate whose frame is no whole number of ticks,
/// one whole-frame delta can put one edge on a boundary and another a tick before one, so every
/// edge already on a boundary is checked, and the first of them (else the first edge) is the one
/// moved to a boundary. `d` as it is with no edges; zero when no such delta lies between.
fn frames_toward_zero(rate: FrameRate, edges: &[Tick], d: Tick) -> Tick {
    let on_grid = |t: Tick| rate.snap(t) == t;
    let Some(&at) = edges.iter().find(|e| on_grid(**e)).or(edges.first()) else {
        return d;
    };
    let to = Tick(at.0.saturating_add(d.0));
    let down = rate.snap(to);
    let mut on = if d.0 >= 0 || down == to { down } else { rate.tick_of(rate.frame_at(to).saturating_add(1)) };
    loop {
        let moved = Tick(on.0.saturating_sub(at.0));
        if moved.0.signum() != d.0.signum() || moved == Tick::ZERO {
            return Tick::ZERO;
        }
        if edges.iter().filter(|e| on_grid(**e)).all(|e| on_grid(Tick(e.0.saturating_add(moved.0)))) {
            return moved;
        }
        // one frame nearer the edge: each step nears it, so the loop ends at the edge at the latest
        let f = rate.frame_at(on);
        on = rate.tick_of(if d.0 > 0 { f.saturating_sub(1) } else { f.saturating_add(1) });
    }
}

/// The length member `m` takes at the lead's new speed (the lead `lead_len` long): its own media at that speed,
/// rounded to the nearest tick. A member or lead without media follows the delta as it is.
fn partner_len(lead: StretchMember, lead_len: Tick, m: StretchMember, edge: Edge, d: Tick) -> Tick {
    if lead.src.0 <= 0 || m.src.0 <= 0 || lead_len.0 <= 0 {
        return stretched(edge, m.dur, d);
    }
    let src = i128::from(lead.src.0);
    let len = (i128::from(m.src.0) * i128::from(lead_len.0) + src / 2) / src;
    i64::try_from(len).map_or_else(|_| stretched(edge, m.dur, d), Tick)
}

/// The delta of a rate stretch led by `lead`, as close to `d` as every member allows: a member longer than the
/// lead grows (or shrinks) by more than the lead, and its neighbour or the one-frame minimum can stop the lead
/// earlier. Zero when nothing fits.
fn fit_stretch(seq: &Sequence, clips: &[ClipId], lead: StretchMember, edge: Edge, d: Tick, grid: (FrameRate, &[Tick]), ctx: &EditCtx) -> Result<Tick> {
    let mut d = d;
    for _ in 0..clips.len() + 2 {
        if d == Tick::ZERO {
            return Ok(d);
        }
        let mut limited = false;
        for &c in clips.iter().filter(|c| **c != lead.id) {
            if let Some(x) = partner_limit(seq, c, lead, edge, d, ctx)? {
                d = x;
                limited = true;
            }
        }
        if !limited {
            return Ok(d);
        }
        d = frames_toward_zero(grid.0, grid.1, d);
    }
    Ok(Tick::ZERO)
}

/// When member `c` has no room for its part of a stretch by `d` led by `lead`: the smaller delta (toward zero) that
/// leaves it inside its room, or zero. `None` when it fits.
fn partner_limit(seq: &Sequence, c: ClipId, lead: StretchMember, edge: Edge, d: Tick, ctx: &EditCtx) -> Result<Option<Tick>> {
    let m = stretch_member(seq, c)?;
    let want = stretch_to(edge, m.dur, partner_len(lead, stretched(edge, lead.dur, d), m, edge, d));
    let room = clamp_rate_stretch(seq, c, edge, want, ctx)?;
    if room == want {
        return Ok(None);
    }
    // the lead length that gives the member the length it has room for: lead.src * allowed / m.src, rounded inwards
    let allowed = stretched(edge, m.dur, room);
    if m.src.0 <= 0 || lead.src.0 < 0 || allowed.0 < 0 {
        return Ok(Some(Tick::ZERO));
    }
    let (num, den) = (i128::from(lead.src.0) * i128::from(allowed.0), i128::from(m.src.0));
    let floor = num / den;
    let ceil = floor + i128::from(num % den != 0);
    let inner = [floor, ceil].into_iter().filter_map(|l| i64::try_from(l).ok()).map(|l| stretch_to(edge, lead.dur, Tick(l))).min_by_key(|x| x.abs());
    Ok(Some(inner.filter(|x| x.0.signum() == d.0.signum() && x.abs() < d.abs()).unwrap_or(Tick::ZERO)))
}

/// Set speed/duration (Clip ▸ Speed/Duration…). `ripple` shifts following material.
pub fn set_speed(seq: &mut Sequence, clip: ClipId, speed: f64, reverse: bool, ripple: bool, ctx: &mut EditCtx) -> Result<()> {
    set_speed_group(seq, &[clip], speed, reverse, ripple, ctx)
}

/// Speed/Duration on a clip and its linked partners on other tracks (its sound) as a single edit.
/// `clips` holds at most one clip per track. Every member takes the speed, and with `ripple` the
/// later material moves once, on the members' tracks and on sync-locked tracks. Rippling each
/// member on its own would move the later clips once per member. When the members' lengths change
/// by different amounts (a split edit), the later material moves by the largest change, so no
/// member is overlapped and the tracks stay in sync. Nothing changes when the edit fails.
pub fn set_speed_group(seq: &mut Sequence, clips: &[ClipId], speed: f64, reverse: bool, ripple: bool, ctx: &mut EditCtx) -> Result<()> {
    if !(speed.is_finite() && speed > 0.0) {
        return Err(EditError::Other("speed must be positive".into()));
    }
    for clip in clips {
        unlocked_track(seq, *clip)?;
    }
    let mut work = seq.clone();
    // Every member's length changes by whole steps of one grid ([`speed_on_frames`]), so an edge on that grid stays on
    // it, a ripple moves the later material by whole steps and a split edit keeps its offset.
    let frames = speed_on_frames(&work, clips, ripple);
    let (rate, sample_rate) = (work.settings.frame_rate, work.settings.sample_rate);
    // per member track: where its later material starts, and by how much the member's length changed
    let mut origins: Vec<(TrackId, Tick, Tick)> = Vec::new();
    for clip in clips {
        let (tid, it) = work.find_item(*clip).ok_or(EditError::NoItem(*clip))?;
        if origins.iter().any(|o| o.0 == tid) {
            return Err(EditError::Other("clips on one track change speed one at a time".into()));
        }
        let src_len = it.source_out() - it.source_in;
        // a tiny speed saturates the cast: keep the clip's end representable
        let room = Tick(Tick::MAX.0.saturating_sub(it.start.0.max(0)));
        let exact = Tick((src_len.0 as f64 / speed).round() as i64).min(room).max(ctx.min_duration);
        let step = round_speed_delta(exact - it.duration, frames, rate, sample_rate);
        let mut new_dur = (it.duration + step).min(room).max(ctx.min_duration);
        let old_end = it.end();
        let tr = work.track(tid).ok_or(EditError::NoTrack(tid))?;
        let (_, next_start) = neighbours(tr, *clip);
        if !ripple {
            new_dur = new_dur.min(next_start - it.start);
        }
        let delta = new_dur - it.duration;
        let (_, it) = work.find_item_mut(*clip).ok_or(EditError::NoItem(*clip))?;
        it.speed = speed;
        it.reverse = reverse;
        it.duration = new_dur;
        let frame = work.settings.frame_rate.frame_duration();
        let track = work.track_mut(tid).ok_or(EditError::NoTrack(tid))?;
        fades_follow_edges(track, *clip);
        if !ripple {
            transitions_stay_within_clips(track, *clip, frame);
        }
        origins.push((tid, old_end, delta));
    }
    let main_from = origins.first().map(|o| o.1).unwrap_or_default();
    let shift = origins.iter().map(|o| o.2).max().unwrap_or_default();
    if ripple && shift != Tick::ZERO {
        for tr in work.all_tracks_mut() {
            if tr.locked {
                continue;
            }
            let member = origins.iter().find(|o| o.0 == tr.id).map(|o| o.1);
            if member.is_none() && !tr.sync_lock {
                continue;
            }
            let from = member.unwrap_or(main_from);
            for i in &mut tr.items {
                if !clips.contains(&i.id) && i.start >= from {
                    // later clips must still end on the representable timeline
                    let start = i.start.0.checked_add(shift.0).filter(|s| s.checked_add(i.duration.0).is_some());
                    i.start = Tick(start.ok_or_else(|| EditError::Other("the speed change would move later clips past the end of the timeline".into()))?);
                }
            }
            tr.sort();
        }
    }
    if ripple {
        let mut spans = Vec::with_capacity(origins.len());
        for (clip, &(_, old_end, delta)) in clips.iter().zip(&origins) {
            spans.push((work.find_item(*clip).ok_or(EditError::NoItem(*clip))?.1.start, old_end, delta));
        }
        captions_follow_speed(&mut work, &spans, shift);
    }
    if ripple {
        transitions_follow_cuts(seq, &mut work);
    }
    work.check().map_err(EditError::Other)?;
    *seq = work;
    Ok(())
}

/// Whether a Speed/Duration change on `clips` changes the members' lengths by whole frames: when a picture is in the
/// group, so it ends on a frame and its sound keeps its length, or when the ripple moves later pictures (on an unlocked
/// sync-locked picture track, from the first member's end), so they move by whole frames. Otherwise the sound alone
/// changes by whole samples, so its end stays on a sample.
fn speed_on_frames(seq: &Sequence, clips: &[ClipId], ripple: bool) -> bool {
    let picture = clips.iter().any(|c| seq.find_item(*c).and_then(|(t, _)| seq.track(t)).is_some_and(|t| t.kind != TrackKind::Audio));
    let from = clips.first().and_then(|c| seq.find_item(*c)).map(|(_, it)| it.end());
    let moves_picture = |end: Tick| seq.all_tracks().any(|t| t.kind != TrackKind::Audio && !t.locked && t.sync_lock && t.items.iter().any(|i| i.start >= end));
    picture || (ripple && from.is_some_and(moves_picture))
}

/// `delta` rounded to the nearest whole frame of `rate` when `frames`, else to the nearest whole sample of
/// `sample_rate` (as it is without a sample rate).
fn round_speed_delta(delta: Tick, frames: bool, rate: FrameRate, sample_rate: u32) -> Tick {
    if frames {
        return rate.snap_nearest(delta);
    }
    let per_second = i64::from(sample_rate);
    if per_second <= 0 {
        return delta;
    }
    Tick::from_units(delta.to_rational_round(1, per_second), per_second)
}

/// Add a transition at the cut between `from` and `to` (or at a single clip edge). One at the other end of a clip it
/// joins gives way where they would cross ([`transitions::fit`] plans a span that leaves both some room).
pub fn add_transition(seq: &mut Sequence, track: TrackId, mut tr: Transition, ctx: &mut EditCtx) -> Result<TransitionId> {
    let frame = seq.settings.frame_rate.sane().frame_duration();
    let t = seq.track_mut(track).ok_or(EditError::NoTrack(track))?;
    if t.locked {
        return Err(EditError::Locked);
    }
    tr.id = TransitionId(ctx.alloc());
    // Replace an existing transition at the same place.
    t.transitions.retain(|x| !(x.range().overlaps(&tr.range()) && (x.from == tr.from || x.to == tr.to)));
    transitions::make_room(t, &tr, frame);
    let id = tr.id;
    t.transitions.push(tr);
    t.sort();
    Ok(id)
}

#[cfg(test)]
mod tests;
