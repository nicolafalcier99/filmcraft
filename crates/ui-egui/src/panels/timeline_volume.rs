//! The Volume line on audio clips (#223): the clip's Volume level over time, with its keyframes,
//! on the same scale as the track faders. The Timeline draws and edits the line with the framework's
//! value line; this module turns a clip's level into the points and keys it shows.
//!
//! Automation ids: `timeline.clip.<id>.volume` (the line) and `timeline.clip.<id>.volume.kf.<n>`
//! (the keyframes).

use std::cmp::Ordering;

use craft::behavior::GestureId;
use craft::timeline::ValueKey;
use filmcraft_project::{ClipId, ItemId, Param, ParamKind, ParamValue, TrackItem};
use filmcraft_time::{FrameRate, Tick};

use super::mixer::{FADER_RANGE, FADER_SCALE};
use super::timeline::lines::{LineData, sampled};

fn level(it: &TrackItem) -> Option<&Param> {
    it.effect("volume")?.param("level")
}

/// The level (dB) the clip plays at timeline time `t`.
fn level_at(it: &TrackItem, t: Tick) -> f64 {
    level(it).map_or(0.0, |p| p.f64_at(it.source_time_at(t)))
}

/// The clip's Volume as a gain at timeline time `t`, for its waveform (1 when Volume is off or
/// bypassed, as the mixer plays it).
pub fn gain_at(it: &TrackItem, t: Tick) -> f32 {
    match it.effect("volume").filter(|e| e.enabled && !e.param("bypass").and_then(|p| p.value.as_bool()).unwrap_or(false)) {
        Some(e) => filmcraft_render::audio::db_to_gain(e.f64_at("level", it.source_time_at(t))),
        None => 1.0,
    }
}

/// Evaluate unanimated gain once per visible waveform. For animated
/// volume, preserve source-time mapping, interpolation and bypass rules.
pub(super) fn waveform_gain(it: &TrackItem) -> impl Fn(Tick) -> f32 + '_ {
    let constant = level(it).is_none_or(|p| p.keyframes.is_empty()).then(|| gain_at(it, it.start));
    move |t| constant.unwrap_or_else(|| gain_at(it, t))
}

/// Timeline time of media time `m`, the inverse of [`TrackItem::moving_source_time_at`].
fn timeline_time(it: &TrackItem, m: Tick) -> Tick {
    let rel = if it.reverse { it.source_out().0.saturating_sub(1).saturating_sub(m.0) } else { m.0.saturating_sub(it.source_in.0) };
    Tick(it.start.0.saturating_add((rel as f64 / it.speed.abs().max(1e-6)).round() as i64))
}

/// Where a keyframe at media time `m` of `it` stands: the timeline time it plays at, and whether that is before the
/// clip (`Less`), on it (`Equal`) or past its end (`Greater`). The clip's first and last moment are on it. Speed
/// changes round each of a clip's times to whole ticks, so a key a few of them past an end (far less than an audio
/// sample) is on that end, and stands there.
pub(super) fn placed(it: &TrackItem, m: Tick) -> (Tick, Ordering) {
    let t = timeline_time(it, m);
    let end = Tick(it.start.0.saturating_add(it.duration.0.max(0)));
    // four media ticks either way, in timeline ticks
    let slack = (4.0 / it.speed.abs().max(1e-6)).ceil() as i64;
    if t.0 < it.start.0.saturating_sub(slack) {
        (t, Ordering::Less)
    } else if t.0 > end.0.saturating_add(slack) {
        (t, Ordering::Greater)
    } else {
        (t.max(it.start).min(end), Ordering::Equal)
    }
}

/// The fader position (0 to 1) of `db`; a level that is not a number sits at the bottom.
fn position(db: f64) -> f32 {
    let p = FADER_SCALE.position(&FADER_RANGE, db) as f32;
    if p.is_finite() { p.clamp(0.0, 1.0) } else { 0.0 }
}

/// The keyframes of `it`'s Volume that play inside the clip, each with the timeline time it plays at. A key trimmed
/// off (before the clip's In or after its Out) still shapes the line's ends but is not one of its keys: held at the
/// clip's edge it would stand on the key there, and a pick there could take it instead.
fn shown_keys(it: &TrackItem) -> impl Iterator<Item = (Tick, &filmcraft_project::Keyframe)> {
    placed_keys(it).filter(|(_, _, shown)| *shown).map(|(t, k, _)| (t, k))
}

/// Every keyframe of `it`'s Volume, with the timeline time it plays at and whether the line shows it.
fn placed_keys(it: &TrackItem) -> impl Iterator<Item = (Tick, &filmcraft_project::Keyframe, bool)> {
    level(it).into_iter().flat_map(|param| param.keyframes.iter()).map(move |k| {
        let (t, side) = placed(it, k.time);
        (t, k, side == Ordering::Equal)
    })
}

/// A keyframe of a clip's Volume.
pub(crate) struct VolumeKey {
    /// The timeline time it plays at.
    pub at: Tick,
    /// Its media time, which the engine names it by.
    pub media: Tick,
    /// Its level (dB).
    pub level: f64,
    /// Whether the Volume line shows it: it is not trimmed off the clip.
    pub shown: bool,
}

/// Every keyframe of `it`'s Volume, also those trimmed off.
pub(crate) fn all_keys(it: &TrackItem) -> impl Iterator<Item = VolumeKey> + '_ {
    placed_keys(it).map(|(at, k, shown)| VolumeKey { at, media: k.time, level: k.value.as_f64().unwrap_or(0.0), shown })
}

/// The Volume line of `it`: its level over the clip, straight when the level is not animated and bent through its
/// keyframes otherwise. The keys sit at the timeline times their media times play at; keys trimmed off the clip are
/// not shown. `None` for a clip without a Volume effect.
pub(super) fn clip_line(it: &TrackItem) -> Option<LineData> {
    let param = level(it)?;
    let end = Tick(it.start.0.saturating_add(it.duration.0.max(0)));
    // Two endpoints exactly describe a constant level. Check the source
    // curve, since keys outside the trim can still shape the visible line.
    if param.keyframes.is_empty() {
        let y = position(level_at(it, it.start));
        let mut points = vec![(it.start, y)];
        if end != it.start {
            points.push((end, y));
        }
        // it reads in dB, worded as the mixer words a level ("-6.0 dB"), not as its place on the fader
        let db = Some(level_at(it, it.start)).filter(|db| db.is_finite());
        let text = db.map(|db| format!("{} dB", super::mixer::db_text(db)));
        return Some(LineData { points, keys: Vec::new(), name: None, text, key: format!("timeline.clip.{}.volume", it.id.0), hidden: (0, 0) });
    }
    let keys: Vec<ValueKey> = shown_keys(it).map(|(t, k)| ValueKey::new(t, position(k.value.as_f64().unwrap_or(0.0)))).collect();
    let hidden = placed_keys(it)
        .filter(|(_, _, shown)| !shown)
        .fold((0u32, 0u32), |(before, after), (t, ..)| if t < it.start { (before.saturating_add(1), after) } else { (before, after.saturating_add(1)) });
    let mut anchors = vec![it.start, end];
    anchors.extend(keys.iter().map(|k| k.at));
    let points = sampled(anchors, |t| position(level_at(it, t)));
    Some(LineData { points, keys, name: None, text: None, key: format!("timeline.clip.{}.volume", it.id.0), hidden })
}

/// The media time and level (dB) of each keyframe of `it` that the Volume line shows at one of the timeline times `at`.
pub(crate) fn keys_at(it: &TrackItem, at: &[Tick]) -> Vec<(Tick, f64)> {
    shown_keys(it).filter(|(t, _)| at.contains(t)).map(|(_, k)| (k.time, k.value.as_f64().unwrap_or(0.0))).collect()
}

/// The media time and level of every keyframe of `it`'s Volume, also those its trim hides.
pub(crate) fn every_key(it: &TrackItem) -> Vec<(Tick, f64)> {
    placed_keys(it).map(|(_, k, _)| (k.time, k.value.as_f64().unwrap_or(0.0))).collect()
}

/// A level (dB) a Shift drag moves: a keyframe's, named by its media time, or with `None` the one of a clip without any.
pub(crate) type Level = (Option<Tick>, f64);

/// How far `levels` can go down and up together between `floor` and `top`: to where the first of them reaches an end.
/// One that is at or past an end from the start does not hold the others.
pub(crate) fn level_room(levels: impl Iterator<Item = f64> + Clone, floor: f64, top: f64) -> (f64, f64) {
    let down = levels.clone().filter(|l| *l > floor).map(|l| floor - l).fold(floor - top, f64::max);
    let up = levels.filter(|l| *l < top).map(|l| top - l).fold(top - floor, f64::min);
    (down, up)
}

/// The range Volume's level can hold (dB).
pub(crate) fn volume_range() -> (f64, f64) {
    match filmcraft_project::find_effect("volume").and_then(|d| d.param("level")).map(|p| &p.kind) {
        Some(ParamKind::Float { min, max, .. }) => (*min, *max),
        _ => (*FADER_RANGE.start(), *FADER_RANGE.end()),
    }
}

/// A drag of the Volume line of one of several selected audio clips, while Shift is held (it may be pressed or let go
/// mid-drag): it moves the level of all of them by the same decibels. Without Shift the dragged clip alone moves and
/// the others stand at the levels they had when the drag began.
#[derive(Clone, Debug)]
pub(crate) struct VolumesDrag {
    /// The gesture.
    pub id: GestureId,
    /// The document (`Session::document_epoch`) and sequence it began in.
    pub document: u64,
    pub sequence: Option<ItemId>,
    /// The clip whose line is dragged.
    pub lead: ClipId,
    /// The level (dB) under the pointer when it began.
    pub from: f64,
    /// The levels it moves, as they were then.
    pub levels: Vec<(ClipId, Level)>,
    /// The level (dB) under the pointer at the last update.
    pub at: f64,
    /// Whether Shift was held at the last update, so the others follow.
    pub together: bool,
    /// Whether Shift has been held at any update of the drag: from then on the drag sets every clip's level itself, so
    /// letting Shift go puts the others back.
    pub taken: bool,
    /// How far (dB) the levels can go down and up together: to where the first of them reaches an end of the range.
    limits: (f64, f64),
    /// How far the dragged clip goes while it goes alone: any way, or with a line of keyframes dragged as a whole, to
    /// where the first of them reaches an end of the range.
    alone: (f64, f64),
}

/// The selected audio clips a Shift drag on the Volume line of `clip` moves together: each selected clip with a Volume on
/// an unlocked track, when `clip` is one of them and not the only one. `None` when the drag is that line's alone.
fn moved_together(session: &filmcraft_engine::Session, clip: ClipId) -> Option<Vec<&TrackItem>> {
    let selection = &session.state.selection;
    let seq = session.active_sequence().filter(|_| selection.contains(&clip))?;
    let items: Vec<&TrackItem> =
        seq.audio_tracks.iter().filter(|t| !t.locked).flat_map(|t| &t.items).filter(|it| selection.contains(&it.id) && level(it).is_some()).collect();
    (items.len() > 1).then_some(items)
}

impl VolumesDrag {
    /// The drag that starts on the line of `clip` at `from` dB; `None` when no other selected clip has a Volume to move
    /// with it, so the drag is that line's alone. `whole`: the Timeline leaves the keys out, so each clip's line is
    /// taken with all of them.
    pub(crate) fn begin(session: &filmcraft_engine::Session, id: GestureId, clip: ClipId, from: f64, whole: bool) -> Option<Self> {
        let items = moved_together(session, clip)?;
        let rate = session.sequence_rate();
        let levels: Vec<(ClipId, Level)> = items.iter().flat_map(|it| levels_at(it, session.playhead(), rate, whole).into_iter().map(|l| (it.id, l))).collect();
        // a dragged clip with one plain level follows the pointer exactly, as its line alone does, so Shift pressed in the
        // middle of the drag makes the others follow it without the dragged clip jumping by how far off its line it was grabbed
        let from = match levels.iter().filter(|(c, _)| *c == clip).collect::<Vec<_>>().as_slice() {
            [(_, (None, level))] => *level,
            _ => from,
        };
        let mut drag = Self::of_levels(session, id, clip, from, levels);
        // one plain level has no shape to keep, so it stays free to follow the pointer, however far under the line's range
        if whole && drag.levels.iter().any(|(c, (time, _))| *c == clip && time.is_some()) {
            let own = drag.levels.iter().filter(|(c, _)| *c == clip).map(|(_, (_, level))| *level);
            drag.alone = level_room(own, *FADER_RANGE.start(), *FADER_RANGE.end());
        }
        Some(drag)
    }

    /// The drag of `levels` that starts on the line of `clip` at `from` dB.
    pub(crate) fn of_levels(session: &filmcraft_engine::Session, id: GestureId, clip: ClipId, from: f64, levels: Vec<(ClipId, Level)>) -> Self {
        let limits = level_room(levels.iter().map(|(_, (_, level))| *level), *FADER_RANGE.start(), *FADER_RANGE.end());
        let (document, sequence) = (session.document_epoch, session.state.active_sequence);
        VolumesDrag {
            id,
            document,
            sequence,
            lead: clip,
            from,
            levels,
            at: from,
            together: false,
            taken: false,
            limits,
            alone: (f64::NEG_INFINITY, f64::INFINITY),
        }
    }

    /// What the levels change by (dB) with the pointer at `to` dB: the same for all, so it ends where the first of them
    /// reaches an end of the range. One that is there from the start stays there and does not hold the others.
    pub(crate) fn change(&self, to: f64) -> f64 {
        (to - self.from).clamp(self.limits.0, self.limits.1)
    }

    /// Each level with the pointer at `to` dB, and Shift held (`together`) or not. Held, every level moves by the same,
    /// so it ends where the first of them reaches an end of the range. Not held, the dragged clip alone follows the
    /// pointer, and every other clip stays at the level it had when the drag began. A level outside the range from the
    /// start (a clip turned further down than the line shows) is not pulled into it: it goes no further out, and moves
    /// with the others towards it. A level past what Volume can hold (an imported timeline can carry -300 dB) comes back
    /// to that limit, so the edit is valid.
    pub(crate) fn moved_by(&self, to: f64, together: bool) -> impl Iterator<Item = (ClipId, Option<Tick>, f64)> + '_ {
        let (floor, top) = (*FADER_RANGE.start(), *FADER_RANGE.end());
        let (min, max) = volume_range();
        let by = if together { self.change(to) } else { (to - self.from).clamp(self.alone.0, self.alone.1) };
        self.levels.iter().map(move |(clip, (time, level))| {
            let by = if together || *clip == self.lead { by } else { 0.0 };
            (*clip, *time, (level + by).clamp(floor.min(*level), top.max(*level)).clamp(min, max))
        })
    }
}

/// The levels of `it` that a Shift drag moves with the playhead at `playhead`: the keyframe on the playhead's frame, or
/// the two around it (one where the clip has none on the other side), also one trimmed off the clip, which still shapes
/// the line there. A clip the playhead is not on moves as a whole, with all its keyframes, and so does one that has none,
/// and with `whole` every clip.
fn levels_at(it: &TrackItem, playhead: Tick, rate: FrameRate, whole: bool) -> Vec<Level> {
    let Some(param) = level(it) else { return Vec::new() };
    let db = |value: &ParamValue| value.as_f64().unwrap_or(0.0);
    if param.keyframes.is_empty() {
        return vec![(None, db(&param.value))];
    }
    let mut keys: Vec<(Tick, Level)> = param.keyframes.iter().map(|k| (timeline_time(it, k.time), (Some(k.time), db(&k.value)))).collect();
    if whole || !it.range().contains(playhead) {
        return param.keyframes.iter().map(|k| (Some(k.time), db(&k.value))).collect();
    }
    keys.sort_by_key(|(t, _)| *t);
    // a keyframe can sit a little off the frame it belongs to: its media's frames are not the sequence's
    let frame = |t: Tick| rate.frame_at(rate.snap_nearest(t));
    let on: Vec<Level> = keys.iter().filter(|(t, _)| frame(*t) == frame(playhead)).map(|(_, l)| *l).collect();
    if !on.is_empty() {
        return on;
    }
    let after = keys.partition_point(|(t, _)| *t < playhead);
    keys[after.saturating_sub(1)..(after + 1).min(keys.len())].iter().map(|(_, l)| *l).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_project::{ItemId, Label};

    fn clip(speed: f64, reverse: bool) -> TrackItem {
        TrackItem {
            custom_label_color: None,
            id: ClipId(1),
            item: ItemId(1),
            name: String::new(),
            label: Label::Iris,
            start: Tick(1_000),
            duration: Tick(4_000),
            source_in: Tick(500),
            speed,
            reverse,
            enabled: true,
            link: None,
            group: None,
            effects: filmcraft_project::effect::intrinsic_audio(),
            markers: Vec::new(),
            gain_db: 0.0,
            frame_hold: None,
            scale_to_frame: false,
            essential: None,
            multicam: None,
            time_interpolation: Default::default(),
            maintain_pitch: false,
            hold_filters: false,
            field_options: None,
            source_channels: Vec::new(),
            audio_stream: 0,
            graphic: None,
        }
    }

    #[test]
    fn keyframes_sit_where_their_media_time_plays() {
        for (speed, reverse) in [(1.0, false), (2.0, false), (0.5, false), (1.0, true), (2.0, true)] {
            let it = clip(speed, reverse);
            for t in [1_000, 1_001, 2_500, 4_999] {
                let m = it.moving_source_time_at(Tick(t));
                assert!((timeline_time(&it, m).0 - t).abs() <= 1, "speed {speed} reverse {reverse}: {t}");
            }
        }
    }

    #[test]
    fn a_flat_volume_uses_two_points_but_trimmed_curves_keep_their_shape() {
        let mut it = clip(1.0, false);
        let line = clip_line(&it).unwrap();
        assert_eq!(line.points, vec![(it.start, position(0.0)), (it.end(), position(0.0))]);
        let param = it.effect_mut("volume").unwrap().param_mut("level").unwrap();
        param.put_keyframe(Tick(0), filmcraft_project::ParamValue::Float(-12.0));
        param.put_keyframe(Tick(5000), filmcraft_project::ParamValue::Float(0.0));
        let curve = clip_line(&it).unwrap();
        assert!(curve.keys.is_empty());
        assert!(curve.points.len() > 2);
        for (t, y) in curve.points {
            assert_eq!(y, position(level_at(&it, t)));
        }
    }

    #[test]
    fn damaged_keyframe_times_do_not_panic() {
        for (speed, reverse) in [(1.0, false), (1e-12, true), (f64::NAN, false), (-3.0, true)] {
            let mut it = clip(speed, reverse);
            let p = it.effect_mut("volume").and_then(|e| e.param_mut("level")).unwrap();
            p.put_keyframe(Tick(i64::MIN), filmcraft_project::ParamValue::Float(f64::NAN));
            p.put_keyframe(Tick(i64::MAX), filmcraft_project::ParamValue::Float(1e300));
            let line = clip_line(&it).expect("the clip has a Volume effect");
            let end = Tick(it.start.0.saturating_add(it.duration.0));
            assert!(line.keys.iter().all(|k| it.start <= k.at && k.at <= end), "keys far off the clip are not shown, speed {speed}");
            assert!(line.keys.iter().all(|k| k.position.is_finite() && (0.0..=1.0).contains(&k.position)), "speed {speed}");
            assert!(line.points.iter().all(|(_, p)| p.is_finite()), "speed {speed}");
            assert!(line.points.windows(2).all(|w| w[0].0 <= w[1].0), "points stay in time order, speed {speed}");
        }
    }

    /// A key trimmed off before the clip's In is not shown, so the key at the In is the only one there and a pick of
    /// it (its menu's Delete) takes that one.
    #[test]
    fn keys_trimmed_off_the_clip_are_not_shown() {
        let mut it = clip(1.0, false);
        let p = it.effect_mut("volume").and_then(|e| e.param_mut("level")).unwrap();
        p.put_keyframe(Tick(100), filmcraft_project::ParamValue::Float(-20.0));
        p.put_keyframe(Tick(500), filmcraft_project::ParamValue::Float(-6.0));
        p.put_keyframe(Tick(2_500), filmcraft_project::ParamValue::Float(0.0));
        let line = clip_line(&it).unwrap();
        assert_eq!(line.keys.iter().map(|k| k.at).collect::<Vec<_>>(), vec![it.start, Tick(3_000)], "the trimmed-off key is not shown");
        assert_eq!(keys_at(&it, &[it.start]), vec![(Tick(500), -6.0)], "the key at the In, not the one trimmed off");
    }

    /// The line's keys and the keys its clip's corners count are all of the Volume's keys: one on the first or the
    /// last moment the line shows is drawn, not hidden, and each corner counts its own side, also of a reversed clip.
    #[test]
    fn every_key_is_drawn_or_counted_hidden_past_its_own_end() {
        for (speed, reverse) in [(1.0, false), (2.0, false), (0.5, false), (1.0, true), (2.0, true)] {
            let mut it = clip(speed, reverse);
            let out = it.source_out().0 - 1;
            let media = |t: i64| {
                let rel = ((t - it.start.0) as f64 * speed) as i64;
                Tick(if reverse { out - rel } else { it.source_in.0 + rel })
            };
            let end = it.end().0;
            let times = [it.start.0 - 200, it.start.0 - 100, it.start.0, it.start.0 + 2_000, end, end + 100].map(media);
            let level = it.effect_mut("volume").and_then(|e| e.param_mut("level")).unwrap();
            for time in times {
                level.put_keyframe(time, filmcraft_project::ParamValue::Float(-6.0));
            }
            let line = clip_line(&it).unwrap();
            assert_eq!(line.hidden, (2, 1), "speed {speed}, reverse {reverse}");
            assert_eq!(line.keys.len() + 3, times.len(), "speed {speed}, reverse {reverse}");
        }
    }

    /// Speed changes round a clip's times to whole ticks, so a key on the clip's first or last moment can come back a
    /// tick past it: after a cut of a stretched clip, after trims that bring its whole length back, and once reversed.
    #[test]
    fn a_key_a_rounding_tick_past_an_end_is_on_the_clip() {
        const FRAME: i64 = 8_467_200_000;
        let keyed = |mut it: TrackItem, media: Tick| {
            let level = it.effect_mut("volume").and_then(|e| e.param_mut("level")).unwrap();
            level.put_keyframe(media, filmcraft_project::ParamValue::Float(-6.0));
            let line = clip_line(&it).unwrap();
            (line.hidden, line.keys.len())
        };
        let stretched = || {
            let mut it = clip(100.0 / 137.0, false);
            it.duration = Tick(137 * FRAME);
            it
        };
        for cut in 1..137 {
            let mut it = stretched();
            let media = it.moving_source_time_at(it.start + Tick(cut * FRAME));
            it.duration = Tick(cut * FRAME);
            assert_eq!(keyed(it, media), ((0, 0), 1), "cut at frame {cut}");
        }
        let mut it = stretched();
        let media = it.moving_source_time_at(it.start);
        it.source_in += Tick(1);
        assert_eq!(keyed(it, media), ((0, 0), 1), "the In edge is a tick later than it was");
        let mut it = clip(1.0, true);
        it.duration = Tick(40 * FRAME);
        let media = it.source_in + Tick(40 * FRAME);
        assert_eq!(keyed(it, media), ((0, 0), 1), "set running forward, then reversed and trimmed to it");
    }

    #[test]
    fn sampled_waveform_matches_animated_volume_at_each_position() {
        for reverse in [false, true] {
            let mut it = clip(1.0, reverse);
            let level = it.effect_mut("volume").unwrap().param_mut("level").unwrap();
            level.put_keyframe(Tick(500), filmcraft_project::ParamValue::Float(-18.0));
            level.put_keyframe(Tick(3500), filmcraft_project::ParamValue::Float(0.0));
            let sample = waveform_gain(&it);
            assert_ne!(sample(Tick(1000)), sample(Tick(4999)));
            for time in [1000, 1500, 3000, 4999] {
                assert_eq!(sample(Tick(time)), gain_at(&it, Tick(time)));
            }
        }
    }

    #[test]
    fn the_waveform_gain_is_the_volume_that_plays() {
        let mut it = clip(1.0, false);
        assert_eq!(waveform_gain(&it)(Tick(2_000)), gain_at(&it, Tick(2_000)));
        assert_eq!(gain_at(&it, Tick(2_000)), 1.0);
        let e = it.effect_mut("volume").unwrap();
        e.param_mut("level").unwrap().value = filmcraft_project::ParamValue::Float(-6.0);
        assert!((gain_at(&it, Tick(2_000)) - 0.501).abs() < 0.01);
        let e = it.effect_mut("volume").unwrap();
        e.param_mut("bypass").unwrap().value = filmcraft_project::ParamValue::Bool(true);
        assert_eq!(gain_at(&it, Tick(2_000)), 1.0, "bypassed");
    }

    /// The gain found once for a clip's waveform is the gain at each time: with a steady level, with a level that has
    /// keyframes, and with Volume bypassed.
    #[test]
    fn the_gain_found_once_for_a_waveform_is_the_gain_at_each_time() {
        let times = [Tick(1_000), Tick(1_400), Tick(2_000), Tick(2_900)];
        let same = |it: &TrackItem, what: &str| {
            let gain = waveform_gain(it);
            for t in times {
                assert_eq!(gain(t), gain_at(it, t), "{what}, at {t:?}");
            }
        };
        let mut it = clip(1.0, false);
        same(&it, "as it comes");
        it.effect_mut("volume").unwrap().param_mut("level").unwrap().value = filmcraft_project::ParamValue::Float(-6.0);
        same(&it, "a steady level");
        let level = it.effect_mut("volume").and_then(|e| e.param_mut("level")).unwrap();
        level.put_keyframe(Tick(500), filmcraft_project::ParamValue::Float(-20.0));
        level.put_keyframe(Tick(2_500), filmcraft_project::ParamValue::Float(0.0));
        same(&it, "a level with keyframes");
        assert_ne!(gain_at(&it, times[0]), gain_at(&it, times[3]), "the premise: the level changes over the clip");
        // a curve that rises past the highest level the clip can play at
        let level = it.effect_mut("volume").and_then(|e| e.param_mut("level")).unwrap();
        level.set_interpolation(0, filmcraft_project::Interpolation::Bezier);
        assert!(level.move_handle(0, filmcraft_project::HandleSide::Out, Tick(1_500), 3e10, Default::default()));
        assert!(times.iter().any(|t| level_at(&it, *t) > 15.0), "the premise: {:?}", times.map(|t| level_at(&it, t)));
        same(&it, "a curve past the range");
        it.effect_mut("volume").unwrap().param_mut("bypass").unwrap().value = filmcraft_project::ParamValue::Bool(true);
        same(&it, "bypassed");
    }
}
