//! The rule for captions as clips are ripple deleted and gaps closed that was in use before captions looked at sound:
//! every caption goes by time. Kept as it was, as the reference for the cases in which nothing else is asked for.

use super::super::*;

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
    delete_items(&mut work, items);
    let mut closed = Vec::with_capacity(spans.len());
    for span in spans.iter().rev() {
        let (span, moving) = ripple_plan(&work, *span, |t| affected.contains(&t), follows_ripple)?;
        if span.duration <= Tick::ZERO {
            continue;
        }
        move_clips_left(&mut work, &moving, span.duration);
        close_captions(&mut work, span);
        closed.push(span);
    }
    if closed.is_empty() && !spans.is_empty() {
        return Err(EditError::Other(SHORTER_THAN_A_FRAME.into()));
    }
    closed.reverse();
    *seq = work;
    Ok(closed)
}

fn close_captions(seq: &mut Sequence, span: TimeRange) {
    let rate = seq.settings.frame_rate;
    let floored = TimeRange::new(rate.snap(span.start), span.duration);
    for track in seq.caption_tracks.iter_mut().filter(|c| follows_ripple(c)) {
        // later captions move by the same length either way, so they have no say
        let mut touched = track.captions.iter().filter(|c| c.end() > floored.start && c.start < span.end());
        let on_frames = touched.all(|c| on_the_frames(rate, c));
        let taken = if on_frames { floored } else { span };
        let cut: HashSet<ClipId> = track.captions.iter().filter(|c| c.start < taken.end() && c.end() > taken.start).map(|c| c.id).collect();
        captions::extract_range(track, taken);
        let shortest = shortest_caption(rate);
        track.captions.retain(|c| c.duration >= shortest || !cut.contains(&c.id));
    }
}

fn ripple_plan(
    seq: &Sequence,
    gap: TimeRange,
    edited: impl Fn(TrackId) -> bool,
    captions: impl Fn(&CaptionTrack) -> bool,
) -> Result<(TimeRange, HashSet<ClipId>)> {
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
    let left_off = |x: &Caption| {
        let kept = (cut.start - x.start).max(Tick::ZERO) + (x.end() - cut.end());
        x.end() > cut.end() && (x.start >= gap.end() || (on_the_frames(rate, x) && (x.start >= cut.end() || kept >= shortest_caption(rate))))
    };
    let on_frames = tracks.iter().any(|t| t.kind == TrackKind::Video && t.items.iter().any(|i| moving.contains(&i.id)))
        || seq.caption_tracks.iter().filter(|&c| captions(c)).any(|c| c.captions.iter().any(left_off));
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
    Ok((TimeRange::from_bounds(gap.end() - by, gap.end()), moving))
}

pub fn close_gap(seq: &mut Sequence, track: TrackId, t: Tick) -> Result<TimeRange> {
    let (gap, moving) = gap_plan(seq, track, t)?;
    move_clips_left(seq, &moving, gap.duration);
    close_captions(seq, gap);
    Ok(gap)
}

fn gap_plan(seq: &Sequence, track: TrackId, t: Tick) -> Result<(TimeRange, HashSet<ClipId>)> {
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
    let (gap, moving) = ripple_plan(seq, TimeRange::from_bounds(prev_end, next_start), |t| t == track, follows_ripple)?;
    if gap.duration <= Tick::ZERO {
        return Err(EditError::Other(SHORTER_THAN_A_FRAME.into()));
    }
    Ok((gap, moving))
}
