//! The waveforms of clips whose audio effects change their sound: the peaks of what the mixer plays of the clip
//! ([`ClipSound`]), made in the background.
//!
//! A clip gets one when the painter shows it, and a new one when its sound changes; the old one stays on show until the
//! new one is ready, and the source's own waveform while there is none. A clip cut or copied from another starts with that
//! one's wave, which stays its old one however soon the other gets a new wave (a cut part of a remixed clip does not:
//! only a whole copy of one does). A change is waited out for [`SETTLE`] first, so a
//! value dragged through a hundred steps makes one new wave, not a hundred. Volume is no part of the sound here: the mixer applies
//! it after the effects, and the painter multiplies it in. Channel Volume and the Panner are part of it.
//!
//! Once a clip has its wave, the sound up to [`ROOM`] seconds past each of its edges is read too, behind the waves still
//! waited for: it is what a trim that makes the clip longer shows before the new wave is made. A change of timing alone
//! (a trim, a new speed) is not waited out. Of a remixed clip only the rest of its plan past the Out edge is read.
//!
//! A read that is put off because media data is still loading (the web build) keeps what was made before it, and the
//! next try goes on from there.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use craft::host::queue::Priority;
use filmcraft_engine::MediaPool;
use filmcraft_project::{ClipId, MediaRef, Project, TrackItem};
use filmcraft_render::SourceProvider;
use filmcraft_render::clip_sound::{ClipSound, same_sound, same_treatment, sound_key};
use filmcraft_time::Tick;

use super::waveforms::{Grid, Lane, Peaks, Repaint, stream_of};
use super::{FilmcraftApp, ItemId};

/// Seconds a clip's sound stays as it is before its wave is made again.
const SETTLE: f64 = 0.25;
/// Seconds of the sound read past each edge of a clip.
const ROOM: f64 = 5.0;
/// Waves made at once: each reads and processes a whole clip, and playback needs the processor too.
const LANES: usize = 2;
/// Passes after which a clip nothing painted again counts as out of sight and its job ends: about a second, so a
/// scroll past a clip and back does not start a long one again.
const GONE: u64 = 60;
/// The most bytes of peaks kept, besides those of the clips on show.
const BUDGET: usize = 64 << 20;

/// The sound of one clip after its effects, as peaks.
pub(super) struct Wave {
    /// What the sound was made from.
    pub(super) key: u64,
    /// The clip as it was then.
    pub(super) clip: TrackItem,
    /// The media item its sound was read from and that item's file or generator; none for a nested sequence.
    media: Option<(ItemId, MediaRef)>,
    /// The rate its samples are counted at.
    pub(super) rate: u32,
    pub(super) peaks: Peaks,
    /// The sound past the clip's edges, once it was read.
    room: OnceLock<Room>,
}

/// What a clip would play in the seconds before and after it, were it made longer.
struct Room {
    /// The seconds `before` and `after` stand for.
    head: f64,
    tail: f64,
    before: Peaks,
    after: Peaks,
}

impl Wave {
    /// The memory its peaks take.
    fn bytes(&self) -> usize {
        self.peaks.bytes() + self.room.get().map_or(0, |room| room.before.bytes() + room.after.bytes())
    }

    /// Whether the sound past the clip's edges was read.
    pub(super) fn has_room(&self) -> bool {
        self.room.get().is_some()
    }

    /// The peaks past an edge that have some of the span between the positions `from` and `to`, which lies outside the
    /// wave, and the span as positions in them.
    pub(super) fn beside(&self, from: f64, to: f64) -> Option<(&Peaks, f64, f64)> {
        let room = self.room.get()?;
        let (peaks, shift, length) =
            if from.max(to) <= 0.0 { (&room.before, room.head, room.head) } else { (&room.after, -self.clip.duration.seconds(), room.tail) };
        let (from, to) = (from + shift, to + shift);
        (from.max(to) > 0.0 && from.min(to) < length).then_some((peaks, from, to))
    }

    /// How far into the wave's sound (seconds) clip `it` is at timeline time `t`: where the wave has the same moment of the
    /// media, so a wave made before a trim or a new speed still lies on the sound.
    pub(super) fn position(&self, it: &TrackItem, t: Tick) -> f64 {
        // a remixed clip plays pieces of its media in an order of their own: only the time in the clip says where it is
        if filmcraft_render::remix::is_remixed(it) {
            return (t - it.start).seconds();
        }
        let made = &self.clip;
        if (made.source_in, made.duration, made.reverse) == (it.source_in, it.duration, it.reverse) && made.speed == it.speed {
            return (t - it.start).seconds();
        }
        let at = it.source_time_at(t);
        let into = if made.reverse { made.source_out() - at } else { at - made.source_in };
        into.seconds() / made.speed.abs().max(1e-6)
    }

    /// Whether the wave was made from `now`, the media its clip reads: a relink keeps the item and changes the file.
    fn is_of(&self, now: Option<(ItemId, &MediaRef)>) -> bool {
        self.media.as_ref().map(|(root, media)| (*root, media)) == now
    }

    /// Whether some of the span between the positions `from` and `to` lies in the wave's sound.
    pub(super) fn covers(&self, from: f64, to: f64) -> bool {
        from.max(to) > 0.0 && from.min(to) < self.clip.duration.seconds()
    }

    /// Whether the wave has the sound of `it`, a clip without a wave of its own yet: it was cut or copied from the
    /// wave's clip. A remix is lent only to a clip that plays all of it as that one does: where a part of one lies cannot
    /// be told from the media it plays.
    fn has_sound_of(&self, project: &Project, it: &TrackItem) -> bool {
        let made = &self.clip;
        let (from, to) = (it.source_in, it.source_out());
        (made.item, made.audio_stream, made.reverse) == (it.item, it.audio_stream, it.reverse)
            && made.source_channels == it.source_channels
            // of a multi-camera source: the same cameras heard, whatever angle the two show
            && stream_of(project, made) == stream_of(project, it)
            && (!filmcraft_render::remix::is_remixed(it) || (made.source_in, made.duration, made.speed) == (it.source_in, it.duration, it.speed))
            && made.source_in <= from
            && to <= made.source_out() + Tick(1)
            // Volume is multiplied in as the wave is painted: it may have changed since
            && same_treatment(made, it)
    }
}

/// The wave to paint of a clip, and whether it is of the clip's sound as it is now.
#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub(super) wave: &'a Wave,
    pub(super) current: bool,
}

/// What is known of a clip that was painted.
struct Watch {
    /// The clip `sound` was worked out for, the session revision it was last compared at, and the rate and width of its
    /// track then.
    clip: TrackItem,
    revision: u64,
    played: (u32, usize),
    /// The key of what the clip plays through its effects: working it out goes through every effect value.
    sound: u64,
    /// The key of the clip's sound now, and the time it has been that since.
    key: u64,
    since: f64,
    /// The key a job was sent for. It stays when the job fails, so a clip that cannot be read is not tried every pass.
    sent: Option<u64>,
    /// Whether that job failed, and how often a linked composition had read again when it was sent: a failed one is
    /// tried once more when that moves.
    failed: bool,
    recoveries: u64,
    /// The key the sound past the edges was sent for.
    room_sent: Option<u64>,
    /// The pass it was last painted in.
    asked: u64,
    /// The wave of the clip this one was cut or copied from, to be kept as its own until its own is made.
    lent: Option<Arc<Wave>>,
    /// What the jobs for the wave and for the sound past the edges had made when a read was put off.
    part: Part,
    room_part: Part,
}

/// The peaks a job has made so far: of the wave in the first, or of the sound before and after the clip.
type Part = [Grid; 2];

/// The waves of the Timeline's clips with effects.
#[derive(Default)]
pub(super) struct EffectWaves {
    /// A clip and those cut or copied from it can have one wave between them.
    shown: HashMap<ClipId, Arc<Wave>>,
    /// The wave a clip had when it was painted with nothing that shapes its sound, and the clip as it was last painted
    /// with its effects. It is shown again only for the sound it was made from, or once the clip has the effects and
    /// settings it was made with or those the clip was last painted with (trimmed or cut meanwhile or not); after another
    /// value it is not. Then it is no longer noted here.
    passed: Mutex<HashMap<ClipId, (Weak<Wave>, TrackItem)>>,
    watched: Mutex<HashMap<ClipId, Watch>>,
    pass: u64,
    sent: AtomicU64,
    /// Jobs by clip, and whether they read the sound past its edges. A job gives the key it was sent for, and what it
    /// read unless it failed.
    lane: Lane<(ClipId, bool), (u64, Option<Made>)>,
}

/// What a job read.
enum Made {
    Wave(Box<Wave>),
    Room(Box<Room>),
    /// It waited for media data that is still loading (the web build), and goes on after a wait from what it had made.
    Deferred(Box<Part>),
}

/// What `read` makes from `part`, or [`Made::Deferred`] when a read in it was put off.
fn unless_deferred(mut part: Part, read: impl FnOnce(&mut Part) -> Option<Made>) -> Option<Made> {
    let _ = filmcraft_media::pending::take();
    read(&mut part).or_else(|| filmcraft_media::pending::is_set().then(|| Made::Deferred(Box::new(part))))
}

/// [`Grid::fill`] with `sound` from sample `from` on. It stops at the first read put off, also one inside a nested
/// sequence, which is silent there instead of failing.
fn fill(grid: &mut Grid, sound: &mut ClipSound, from: i64, samples: i64, cancelled: &dyn Fn() -> bool) -> bool {
    let rate = sound.sample_rate();
    grid.fill(rate, samples, |start, n| {
        if cancelled() {
            return None;
        }
        sound.read(from + start, n).filter(|_| !filmcraft_media::pending::is_set())
    })
}

/// Puts what a job read of `clip` on show.
fn keep(shown: &mut HashMap<ClipId, Arc<Wave>>, clip: ClipId, key: u64, made: Made) {
    match made {
        Made::Wave(wave) => {
            shown.insert(clip, Arc::new(*wave));
        }
        // only beside the wave of the same sound
        Made::Room(room) => {
            if let Some(wave) = shown.get(&clip).filter(|wave| wave.key == key && wave.clip.id == clip) {
                // read once for a wave: a second one says the same
                let _ = wave.room.set(*room);
            }
        }
        Made::Deferred(_) => {}
    }
}

impl EffectWaves {
    /// Takes the finished waves, ends the jobs of clips out of sight, and over the budget drops the waves out of sight.
    /// Once per pass before the Timeline is shown.
    pub(super) fn pump(&mut self, ctx: &egui::Context) {
        self.pump_to(ctx, BUDGET);
    }

    fn pump_to(&mut self, ctx: &egui::Context, budget: usize) {
        self.pass += 1;
        let EffectWaves { shown, watched, pass, lane, .. } = self;
        let Some(queue) = lane.ready_with(ctx, LANES) else { return };
        // without threads (wasm32) the queue runs nothing by itself: one job a pass
        #[cfg(target_arch = "wasm32")]
        queue.run_inline(1);
        let watched = watched.get_mut().unwrap_or_else(|e| e.into_inner());
        watched.retain(|_, watch| *pass - watch.asked <= GONE);
        // before any new wave takes the place of the one a clip was lent
        for (clip, watch) in watched.iter_mut() {
            if let Some(wave) = watch.lent.take() {
                shown.insert(*clip, wave);
            }
        }
        queue.reprioritize(|(clip, _), priority| watched.contains_key(clip).then_some(priority));
        while let Some(done) = queue.try_recv() {
            let (clip, room) = done.key;
            match done.result {
                (key, Some(Made::Deferred(made))) => {
                    if let Some(watch) = watched.get_mut(&clip) {
                        let (sent, part) = if room { (&mut watch.room_sent, &mut watch.room_part) } else { (&mut watch.sent, &mut watch.part) };
                        if *sent == Some(key) {
                            // sent again once it has waited as a changed sound does
                            (*sent, *part, watch.since) = (None, *made, ctx.input(|i| i.time));
                        }
                    }
                }
                (key, Some(made)) => keep(shown, clip, key, made),
                (key, None) => {
                    if let Some(watch) = watched.get_mut(&clip).filter(|_| !room) {
                        watch.failed |= watch.sent == Some(key);
                    }
                }
            }
        }
        self.passed.get_mut().unwrap_or_else(|e| e.into_inner()).retain(|_, (wave, _)| wave.strong_count() > 0);
        // a wave two clips have is counted once, and its memory is free when the last of them lets it go
        let mut counted = HashSet::new();
        let mut bytes = shown.values().filter(|wave| counted.insert(Arc::as_ptr(wave))).map(|wave| wave.bytes()).sum::<usize>();
        if bytes > budget {
            shown.retain(|clip, wave| {
                let keep = bytes <= budget || watched.contains_key(clip);
                if !keep && Arc::strong_count(wave) == 1 {
                    bytes -= wave.bytes();
                }
                keep
            });
        }
    }

    /// Drops the waves of the clips of `item` and the jobs that make them.
    pub(super) fn forget(&mut self, item: ItemId) {
        let watched = self.watched.get_mut().unwrap_or_else(|e| e.into_inner());
        if let Some(queue) = self.lane.existing() {
            queue.reprioritize(|(clip, _), priority| watched.get(clip).is_none_or(|watch| watch.clip.item != item).then_some(priority));
            while let Some(done) = queue.try_recv() {
                if let (key, Some(made)) = done.result {
                    keep(&mut self.shown, done.key.0, key, made);
                }
            }
        }
        self.shown.retain(|_, wave| wave.clip.item != item);
        watched.retain(|_, watch| watch.clip.item != item);
    }

    /// Notes that `clip` is painted with nothing that shapes its sound: its wave is of a sound it no longer has.
    pub(super) fn pass_over(&self, clip: ClipId) {
        let Some(wave) = self.shown.get(&clip) else { return };
        let watched = self.watched.lock().unwrap_or_else(|e| e.into_inner());
        let mut passed = self.passed.lock().unwrap_or_else(|e| e.into_inner());
        // the first pass over a wave has the clip as it was with its effects
        if passed.get(&clip).is_none_or(|(old, _)| !std::ptr::eq(old.as_ptr(), Arc::as_ptr(wave))) {
            let effected = watched.get(&clip).map_or(&wave.clip, |watch| &watch.clip);
            passed.insert(clip, (Arc::downgrade(wave), effected.clone()));
        }
    }

    /// The peaks on show of `clip` after its effects.
    pub(super) fn peaks(&self, clip: ClipId) -> Option<&Peaks> {
        self.shown.get(&clip).map(|wave| &wave.peaks)
    }

    /// How many jobs were sent.
    pub(super) fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// Whether no clip in sight waits for a wave: each was sent for, and no job is left.
    pub(super) fn settled(&self) -> bool {
        let watched = self.watched.lock().unwrap_or_else(|e| e.into_inner());
        let shown = |clip: &ClipId, key: u64| self.shown.get(clip).is_some_and(|wave| wave.key == key && wave.clip.id == *clip);
        self.lane.idle() && watched.iter().all(|(clip, watch)| watch.sent == Some(watch.key) || shown(clip, watch.key))
    }

    /// The wave to paint of `it`, a clip with effects that shape its sound, sending the job that makes a new one when its
    /// sound changed and has settled. `sequence` is the one it is in, with the rate and width (channels) its track plays
    /// at; `ctx` is what the finished job wakes.
    pub(super) fn request(&self, app: &FilmcraftApp, ctx: &egui::Context, (sequence, played): (ItemId, (u32, usize)), it: &TrackItem) -> Option<Shown<'_>> {
        let queue = self.lane.existing()?;
        let project = &app.session.project;
        let (now, revision) = (ctx.input(|i| i.time), app.session.revision);
        let mut watched = self.watched.lock().unwrap_or_else(|e| e.into_inner());
        // Replaced by another item: nothing known of the old one holds, and its job makes a sound the clip no longer has.
        if watched.get(&it.id).is_some_and(|watch| watch.clip.item != it.item) {
            watched.remove(&it.id);
            queue.reprioritize(|(clip, _), priority| (*clip != it.id).then_some(priority));
        }
        let same = |watch: &&Watch| watch.revision == revision || (watch.played == played && same_sound(&watch.clip, it));
        let known = watched.get(&it.id).filter(same).map(|watch| watch.sound);
        let sound = known.unwrap_or_else(|| sound_key(played.0, played.1, it));
        let nested = project.sequence(it.item).is_some();
        let inside = if nested { app.tl.peaks.sequence_content(app, it.item) } else { app.tl.peaks.source_generation(app, it.item) };
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (sound, inside).hash(&mut h);
            h.finish()
        };
        // a clip seen for the first time has nothing to wait out
        let watch = watched.entry(it.id).or_insert_with(|| Watch {
            clip: it.clone(),
            revision,
            played,
            sound,
            key,
            since: f64::NEG_INFINITY,
            sent: None,
            failed: false,
            recoveries: 0,
            room_sent: None,
            asked: self.pass,
            lent: None,
            part: Part::default(),
            room_part: Part::default(),
        });
        // a trim or a new speed is one change, not a value on its way
        let timing = known.is_none() && watch.played == played && watch.clip.effects == it.effects;
        if known.is_none() {
            (watch.clip, watch.played, watch.sound) = (it.clone(), played, sound);
        }
        (watch.revision, watch.asked) = (revision, self.pass);
        if watch.key != key {
            (watch.key, watch.since, watch.failed) = (key, if timing { f64::NEG_INFINITY } else { now }, false);
            (watch.room_sent, watch.part, watch.room_part) = (None, Part::default(), Part::default());
            // the job on its way makes a sound the clip no longer has
            if watch.sent.take().is_some() {
                queue.reprioritize(|(clip, _), priority| (*clip != it.id).then_some(priority));
            }
        }
        let media = project.resolve_media(it.item).map(|(root, m, _)| (root, &m.media));
        // a nest can play any linked composition
        let linked = !nested && MediaPool::names_link(project, it.item);
        let recoveries = if nested {
            app.tl.peaks.retry_signal(app)
        } else {
            media.map_or(0, |(root, _)| app.session.media.recoveries_of(root)) + if linked { app.tl.peaks.retry.tick() } else { 0 }
        };
        if watch.failed && watch.recoveries != recoveries {
            (watch.sent, watch.failed) = (None, false);
        } else if watch.failed && (nested || linked) {
            app.tl.peaks.retry.want();
        }
        // a wave passed over while the clip was as its source is for the very sound it was made from, for the effects it
        // was made with, or for those the clip had then
        let passed = self.passed.lock().unwrap_or_else(|e| e.into_inner()).get(&it.id).cloned();
        let noted = |wave: &Arc<Wave>| passed.as_ref().is_some_and(|(old, _)| std::ptr::eq(old.as_ptr(), Arc::as_ptr(wave)));
        let as_then = passed.as_ref().is_some_and(|(_, then)| same_treatment(then, it));
        // the effects are compared only for a noted wave
        let usable = |wave: &&Arc<Wave>| !noted(wave) || as_then || wave.key == key || same_treatment(&wave.clip, it);
        let own = self.shown.get(&it.id).filter(|wave| wave.clip.item == it.item && wave.is_of(media)).filter(usable);
        let have = own.or_else(|| self.shown.values().filter(usable).find(|wave| wave.has_sound_of(project, it) && wave.is_of(media)));
        if own.is_none() {
            watch.lent = have.cloned();
        }
        // back at a sound or at effects the wave is usable for: it is the clip's old one again, to stay while the next is
        // made
        if have.is_some_and(|wave| wave.key == key || noted(wave)) {
            self.passed.lock().unwrap_or_else(|e| e.into_inner()).remove(&it.id);
        }
        let shown = have.map(|wave| Shown { wave, current: wave.key == key && wave.clip.id == it.id });
        if let Some(Shown { wave, current: true }) = shown {
            // As for the wave itself: a file that is not open yet is not opened here, on the interface thread.
            let readable = || nested || (app.session.media.is_open(project, it.item) && app.session.source(it.item).is_some());
            // a remix that ends where its plan does has nothing past its edges
            let nothing_past = filmcraft_render::remix::is_remixed(it) && plan_past(it) == Tick::ZERO;
            if !wave.has_room() && watch.room_sent != Some(key) && !nothing_past && readable() {
                let left = watch.since + SETTLE - now;
                if left > 0.0 {
                    ctx.request_repaint_after(Duration::from_secs_f64(left));
                    return shown;
                }
                watch.room_sent = Some(key);
                let (project, clip) = (project.clone(), it.clone());
                let provider = app.session.media.provider(project.clone(), app.session.services.clone()).stop_on_failed_links(Default::default());
                let wake = Repaint::of(ctx);
                let part = std::mem::take(&mut watch.room_part);
                queue.submit((it.id, true), Priority::BACKGROUND, move |cancel| {
                    let _wake = wake;
                    let made = unless_deferred(part, |part| {
                        let cancelled = || cancel.is_cancelled() || provider.link_failure().is_some();
                        let room = read_room(&project, sequence, &clip, &provider, part, &cancelled);
                        room.map(|room| Made::Room(Box::new(room)))
                    });
                    (key, made.filter(|_| provider.link_failure().is_none()))
                });
            }
            return shown;
        }
        if watch.sent == Some(key) {
            return shown;
        }
        let left = watch.since + SETTLE - now;
        if left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
            return shown;
        }
        // No source, or its file is still being opened for the waveform: try again on a later pass.
        if !nested && !(app.session.media.is_open(project, it.item) && app.session.source(it.item).is_some()) {
            return shown;
        }
        (watch.sent, watch.failed, watch.recoveries) = (Some(key), false, recoveries);
        self.sent.fetch_add(1, Ordering::Relaxed);
        let (project, clip) = (project.clone(), it.clone());
        // a failed read of a linked composition is heard as silence: watched, so that it is not drawn as such
        let provider = app.session.media.provider(project.clone(), app.session.services.clone()).stop_on_failed_links(Default::default());
        let wake = Repaint::of(ctx);
        // of the clips in sight the short ones first, so a long recording does not keep the others waiting
        let minutes = (it.duration.seconds() / 60.0).clamp(0.0, 90.0) as u32;
        let part = std::mem::take(&mut watch.part);
        queue.submit((it.id, false), Priority(Priority::VISIBLE.0 - minutes), move |cancel| {
            let _wake = wake;
            let made = unless_deferred(part, |[part, _]| {
                let cancelled = || cancel.is_cancelled() || provider.link_failure().is_some();
                let wave = read_wave(&project, sequence, clip, &provider, key, part, &cancelled);
                wave.map(|wave| Made::Wave(Box::new(wave)))
            });
            (key, made.filter(|_| provider.link_failure().is_none()))
        });
        shown
    }
}

/// How much of its plan a remixed clip has left past its Out edge.
fn plan_past(it: &TrackItem) -> Tick {
    let plan = filmcraft_render::remix::Remix::of(it).map_or(Tick::ZERO, |remix| remix.len());
    (plan - it.duration).max(Tick::ZERO)
}

/// The wave of `clip` of sequence `sequence`, `None` when its sound cannot be read or `cancelled` says so. `part` holds
/// what an earlier try made of it.
fn read_wave(
    project: &Project,
    sequence: ItemId,
    clip: TrackItem,
    sources: &dyn SourceProvider,
    key: u64,
    part: &mut Grid,
    cancelled: &dyn Fn() -> bool,
) -> Option<Wave> {
    let mut sound = ClipSound::of(project, sequence, clip.id, sources)?;
    let (rate, length) = (sound.sample_rate(), sound.len());
    let media = project.resolve_media(clip.item).map(|(root, m, _)| (root, m.media.clone()));
    if !fill(part, &mut sound, 0, length, cancelled) {
        return None;
    }
    let peaks = Peaks::new(std::mem::take(&mut part.peaks));
    Some(Wave { key, clip, media, rate, peaks, room: OnceLock::new() })
}

/// The sound `clip` of sequence `sequence` would play past its edges, as far as [`ROOM`] and its media go; of a remixed
/// clip the rest of its plan past the Out edge. `part` holds what an earlier try made of it.
fn read_room(
    project: &Project,
    sequence: ItemId,
    clip: &TrackItem,
    sources: &dyn SourceProvider,
    part: &mut Part,
    cancelled: &dyn Fn() -> bool,
) -> Option<Room> {
    let (head, tail) = if filmcraft_render::remix::is_remixed(clip) {
        // the plan counts from the clip's start, so the In edge stays where it is
        (Tick::ZERO, plan_past(clip))
    } else {
        let length = project.item(clip.item).map(|item| item.duration()).filter(|length| *length > Tick::ZERO);
        let past = length.map(|length| length - clip.source_out());
        // a reversed clip starts at the end of what it plays
        let (head, tail) = if clip.reverse { (past, Some(clip.source_in)) } else { (Some(clip.source_in), past) };
        let speed = clip.speed.abs().max(1e-6);
        let room = |media: Option<Tick>| Tick::from_seconds_f64(media.map_or(ROOM, |media| (media.seconds() / speed).clamp(0.0, ROOM)));
        (room(head), room(tail))
    };
    let mut wider = clip.clone();
    filmcraft_edit::move_edge(&mut wider, filmcraft_edit::Edge::In, Tick::ZERO - head, false);
    filmcraft_edit::move_edge(&mut wider, filmcraft_edit::Edge::Out, tail, true);
    let mut sound = ClipSound::of_item(project, sequence, &wider, sources)?;
    let (rate, length) = (sound.sample_rate(), sound.len());
    let samples = |t: Tick| t.to_units_floor(i64::from(rate));
    let [before, after] = part;
    if !fill(before, &mut sound, 0, samples(head), cancelled) || !fill(after, &mut sound, length - samples(tail), samples(tail), cancelled) {
        return None;
    }
    let peaks = |grid: &mut Grid| Peaks::new(std::mem::take(&mut grid.peaks));
    Some(Room { head: head.seconds(), tail: tail.seconds(), before: peaks(before), after: peaks(after) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_time::TICKS_PER_SECOND;

    fn seconds(s: f64) -> Tick {
        Tick((s * TICKS_PER_SECOND as f64) as i64)
    }

    /// An audio clip of the demo, 4 s of its media from 10 s in, at 20 s.
    fn clip() -> TrackItem {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let mut it = session.active_sequence().and_then(|q| q.audio_tracks.iter().flat_map(|t| &t.items).next()).cloned().expect("an audio clip");
        (it.start, it.source_in, it.duration) = (seconds(20.0), seconds(10.0), seconds(4.0));
        it
    }

    fn wave(clip: TrackItem, peaks: usize) -> Wave {
        Wave { key: 1, clip, media: None, rate: 48_000, peaks: Peaks::new(vec![(-0.5, 0.5); peaks]), room: OnceLock::new() }
    }

    /// While a clip is trimmed, moved or played at another speed and its new wave is not there yet, the old one lies on
    /// the same moments of the media; where it has none, it says so.
    #[test]
    fn an_older_wave_lies_on_the_same_media() {
        for reverse in [false, true] {
            for speed in [1.0, 2.0] {
                let mut made = clip();
                (made.reverse, made.speed) = (reverse, speed);
                let wave = wave(made.clone(), 750);
                let mut now = made.clone();
                now.start = seconds(50.0);
                assert!((wave.position(&now, seconds(51.0)) - 1.0).abs() < 1e-6, "moved");
                // the first second cut off, and another half second added at the end
                (now.start, now.duration) = (seconds(21.0), seconds(3.5));
                now.source_in = made.source_in + if reverse { seconds(-0.5 * speed) } else { seconds(speed) };
                for (at, want) in [(21.0, 1.0), (23.0, 3.0), (24.2, 4.2)] {
                    let got = wave.position(&now, seconds(at));
                    assert!((got - want).abs() < 1e-5, "at {at}: {got}, not {want} (reversed {reverse}, speed {speed})");
                }
                assert!(wave.covers(3.9, 4.1) && !wave.covers(4.1, 4.3) && !wave.covers(-0.2, -0.1));
                // half as fast over the same media
                let mut slower = made.clone();
                (slower.speed, slower.duration) = (speed / 2.0, seconds(8.0));
                let got = wave.position(&slower, seconds(24.0));
                assert!((got - 2.0).abs() < 1e-5, "slower: {got}");
            }
        }
    }

    /// A linked composition whose sound failed while its wave was made has no wave, not a flat one, and is read once
    /// more when it reads again.
    #[test]
    fn a_wave_that_failed_on_a_link_is_made_after_its_recovery() {
        use super::super::waveforms::flaky_link;
        let ctx = egui::Context::default();
        let (mut app, item, clip, link) = flaky_link::demo(&ctx);
        let sequence = app.session.state.active_sequence.unwrap();
        let it = app.session.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let ask = |app: &mut FilmcraftApp| {
            app.tl.peaks.effects.pump(&ctx);
            app.tl.peaks.effects.request(app, &ctx, (sequence, (48_000, 2)), &it);
            while !app.tl.peaks.effects.lane.idle() {
                app.tl.peaks.effects.pump(&ctx);
                std::thread::yield_now();
            }
        };
        link.fail.store(true, Ordering::Relaxed);
        ask(&mut app);
        ask(&mut app);
        assert!(app.tl.peaks.effects.peaks(clip).is_none(), "silence is not its wave");
        assert_eq!(app.tl.peaks.effects.sent(), 1, "not tried every pass");
        link.fail.store(false, Ordering::Relaxed);
        flaky_link::recover(&app, item, &link);
        ask(&mut app);
        assert_eq!(app.tl.peaks.effects.sent(), 2);
        let wave = app.tl.peaks.effect_peaks(clip).expect("a wave after the recovery");
        assert!(wave.iter().any(|(_, high)| *high > 0.0));
    }

    /// A source of constant sound whose reads fail: the first one only, as data still loading, or every one for good.
    struct Unread {
        info: filmcraft_media::MediaInfo,
        deferred: std::sync::atomic::AtomicBool,
        broken: bool,
    }

    impl filmcraft_media::MediaSource for Unread {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.info
        }
        fn video_frame(&self, _: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::NoStream("video"))
        }
        fn audio(&self, _: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            if self.broken {
                return Err(filmcraft_media::MediaError::Decode("broken".into()));
            }
            if self.deferred.swap(false, Ordering::Relaxed) {
                return Err(filmcraft_media::MediaError::Io(filmcraft_media::pending::would_block().to_string()));
            }
            Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![vec![0.5; frames]; 2] })
        }
        fn audio_stream(&self, _: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.audio(start, frames, sample_rate)
        }
    }

    /// A clip with only a Panner whose sound cannot be read has no wave, not a flat one: a deferred read is tried again
    /// after a wait, a broken one is not tried every pass.
    #[test]
    fn a_wave_of_a_failed_read_is_not_kept() {
        for broken in [false, true] {
            let ctx = egui::Context::default();
            craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
                .jobs(Arc::new(craft::host::InlineJobs))
                .install(&ctx);
            let mut session = filmcraft_engine::Session::default();
            session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
            let mut app = FilmcraftApp::new(session, &ctx);
            let sequence = app.session.state.active_sequence.unwrap();
            let mut it = app.session.active_sequence().and_then(|q| q.audio_tracks.iter().flat_map(|t| &t.items).next()).cloned().unwrap();
            let project = Arc::make_mut(&mut app.session.project);
            let stored = project.sequence_mut(sequence).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items).find(|i| i.id == it.id).unwrap();
            stored.effect_mut("panner").unwrap().param_mut("balance").unwrap().value = filmcraft_project::ParamValue::Float(30.0);
            it = stored.clone();
            let item = app.session.project.resolve_media(it.item).unwrap().0;
            let info = app.session.source(item).unwrap().info().clone();
            app.session.media.insert(item, Arc::new(Unread { info, deferred: true.into(), broken }));
            let mut time = 0.0;
            let mut pass = |app: &mut FilmcraftApp, later: f64| {
                time += later;
                let mut output = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| {
                    app.tl.peaks.effects.pump(ui.ctx());
                    app.tl.peaks.effects.request(app, ui.ctx(), (sequence, (48_000, 2)), &it);
                });
                output.textures_delta.clear();
            };
            pass(&mut app, 0.0);
            pass(&mut app, 0.0);
            assert!(app.tl.peaks.effect_peaks(it.id).is_none(), "silence is not its wave (broken {broken})");
            assert_eq!(app.tl.peaks.effects.sent(), 1, "not tried every pass (broken {broken})");
            for _ in 0..4 {
                pass(&mut app, 1.0);
            }
            if broken {
                assert!(app.tl.peaks.effect_peaks(it.id).is_none(), "nothing to draw of a broken file");
                assert_eq!(app.tl.peaks.effects.sent(), 1, "a broken read is not repeated");
            } else {
                let wave = app.tl.peaks.effect_peaks(it.id).expect("the wave, once the data is here");
                assert!(wave.iter().all(|(_, high)| *high > 0.1), "right from its first moment");
                assert_eq!(app.tl.peaks.effects.sent(), 2);
            }
        }
    }

    /// A source whose level changes each second, which puts off the first read that reaches each of `later`, and
    /// notes where every read starts.
    struct Spotty {
        info: filmcraft_media::MediaInfo,
        later: Mutex<Vec<i64>>,
        reads: Arc<Mutex<Vec<i64>>>,
    }

    impl filmcraft_media::MediaSource for Spotty {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.info
        }
        fn video_frame(&self, _: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::NoStream("video"))
        }
        fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.reads.lock().unwrap().push(start);
            let mut later = self.later.lock().unwrap();
            if let Some(i) = later.iter().position(|at| (start..start + frames as i64).contains(at)) {
                later.remove(i);
                return Err(filmcraft_media::MediaError::Io(filmcraft_media::pending::would_block().to_string()));
            }
            let samples: Vec<f32> = (start..start + frames as i64).map(|i| (i.div_euclid(48_000).rem_euclid(7) + 1) as f32 * 0.1).collect();
            Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![samples; 2] })
        }
        fn audio_stream(&self, _: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.audio(start, frames, sample_rate)
        }
    }

    /// The wave of a clip of 14 s with a Panner, whose source puts off a read at each of `later`; a nest of that sound
    /// with `nested`. The wave, where the reads started and how many jobs were sent.
    fn spotty_wave(later: &[i64], nested: bool) -> (Vec<(f32, f32)>, Vec<i64>, u64) {
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let mut app = FilmcraftApp::new(session, &ctx);
        let sequence = app.session.state.active_sequence.unwrap();
        let clip = app.session.active_sequence().and_then(|q| q.audio_tracks.iter().flat_map(|t| &t.items).next()).cloned().unwrap();
        let item = app.session.project.resolve_media(clip.item).unwrap().0;
        let info = app.session.source(item).unwrap().info().clone();
        let project = Arc::make_mut(&mut app.session.project);
        let inner = nested.then(|| {
            let settings = project.sequence(sequence).unwrap().settings.clone();
            let inner = project.new_sequence("inner", settings, 0, 1, None);
            let mut sound = clip.clone();
            (sound.id, sound.start, sound.source_in, sound.duration) = (ClipId(90_000), Tick::ZERO, Tick::ZERO, seconds(14.0));
            project.sequence_mut(inner).unwrap().audio_tracks[0].items.push(sound);
            inner
        });
        let stored = project.sequence_mut(sequence).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items).find(|i| i.id == clip.id).unwrap();
        (stored.source_in, stored.duration, stored.item) = (Tick::ZERO, seconds(14.0), inner.unwrap_or(stored.item));
        stored.effect_mut("panner").unwrap().param_mut("balance").unwrap().value = filmcraft_project::ParamValue::Float(30.0);
        let it = stored.clone();
        let reads = Arc::new(Mutex::new(Vec::new()));
        app.session.media.insert(item, Arc::new(Spotty { info, later: Mutex::new(later.to_vec()), reads: reads.clone() }));
        for pass in 0..12 {
            let mut output = ctx.run_ui(egui::RawInput { time: Some(f64::from(pass)), ..Default::default() }, |ui| {
                app.tl.peaks.effects.pump(ui.ctx());
                app.tl.peaks.effects.request(&app, ui.ctx(), (sequence, (48_000, 2)), &it);
            });
            output.textures_delta.clear();
        }
        let wave = app.tl.peaks.effect_peaks(it.id).expect("a wave").to_vec();
        let reads = reads.lock().unwrap().clone();
        (wave, reads, app.tl.peaks.effects.sent())
    }

    /// A read put off late in a long clip goes on from there: what was made before it is kept and not read again.
    #[test]
    fn a_put_off_wave_goes_on_where_it_stopped() {
        for nested in [false, true] {
            let (whole, once, _) = spotty_wave(&[], nested);
            let (wave, reads, sent) = spotty_wave(&[5 * 48_000, 9 * 48_000, 13 * 48_000], nested);
            assert_eq!(sent, 4, "three reads put off (nested {nested})");
            assert!(wave == whole, "full and right (nested {nested})");
            let early = |reads: &[i64]| reads.iter().filter(|start| **start < 4 * 48_000).count();
            assert_eq!(early(&reads), early(&once), "the first seconds are read once (nested {nested})");
        }
    }

    /// A remix of `clip`'s 4 s, its halves changed about.
    fn remix(it: &mut TrackItem) {
        use filmcraft_render::remix::{Remix, TickPiece};
        let half = Tick(it.duration.0 / 2);
        let pieces = vec![TickPiece { src: it.source_in + half, len: half }, TickPiece { src: it.source_in, len: half }];
        Remix { target: it.duration, segments: 50.0, variations: 50.0, original: it.duration, xfade: Tick::ZERO, pieces }.store(it);
    }

    /// A copy of a remixed clip is lent its wave; a part of one is not, and a trimmed one's wave stays at the time in the
    /// clip, where the plan puts it, not at the media time.
    #[test]
    fn a_remixed_wave_is_lent_to_a_whole_copy_and_placed_by_the_time_in_the_clip() {
        let project = Project::new("p");
        let mut made = clip();
        remix(&mut made);
        let wave = wave(made.clone(), 750);
        let mut copy = made.clone();
        (copy.id, copy.start) = (ClipId(9_000), seconds(60.0));
        assert!(wave.has_sound_of(&project, &copy), "a copy");
        let mut part = copy.clone();
        (part.source_in, part.duration) = (seconds(11.0), seconds(3.0));
        assert!(!wave.has_sound_of(&project, &part), "a part");
        let mut faster = copy.clone();
        faster.speed = 2.0;
        assert!(!wave.has_sound_of(&project, &faster), "another speed");
        let mut trimmed = made.clone();
        (trimmed.start, trimmed.source_in, trimmed.duration) = (seconds(21.0), seconds(11.0), seconds(3.0));
        assert!((wave.position(&trimmed, seconds(22.0)) - 1.0).abs() < 1e-6, "by the time in the clip");
    }

    /// Clips of a multi-camera source are lent a wave only where the same cameras are heard: of a source that switches
    /// audio those of the same angle, of one that does not any of them.
    #[test]
    fn a_wave_is_lent_between_the_angles_that_sound_the_same() {
        use filmcraft_project::multicam::{Camera, MulticamAudio, MulticamSel, MulticamSource};
        let mut project = Project::new("p");
        let source = project.new_sequence("cameras", Default::default(), 0, 2, None);
        for audio in [MulticamAudio::SwitchAudio, MulticamAudio::Camera1, MulticamAudio::AllCameras] {
            let sequence = project.sequence_mut(source).unwrap();
            let cameras = sequence.audio_tracks.iter().zip(900..).map(|(track, video)| Camera {
                name: "camera".into(),
                video_track: Some(filmcraft_project::TrackId(video)),
                audio_tracks: vec![track.id],
                enabled: true,
                source: None,
            });
            sequence.multicam = Some(MulticamSource { cameras: cameras.collect(), audio, sync: String::new() });
            let mut made = clip();
            (made.item, made.multicam) = (source, Some(MulticamSel { enabled: true, angle: 0 }));
            let mut other = made.clone();
            (other.id, other.multicam) = (ClipId(9_000), Some(MulticamSel { enabled: true, angle: 1 }));
            let lent = wave(made, 750).has_sound_of(&project, &other);
            assert_eq!(lent, audio != MulticamAudio::SwitchAudio, "{audio:?}");
        }
    }

    /// A remix plays nothing past its plan: of a remixed clip that ends there no sound past its edges is read.
    #[test]
    fn a_remixed_clip_reads_no_sound_past_its_edges() {
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(std::sync::Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let mut app = FilmcraftApp::new(session, &ctx);
        let sequence = app.session.state.active_sequence.unwrap();
        let q = app.session.active_sequence().unwrap();
        let mut it = q.audio_tracks.iter().flat_map(|t| &t.items).next().cloned().expect("an audio clip");
        let remix = filmcraft_render::remix::Remix {
            target: it.duration,
            segments: 50.0,
            variations: 50.0,
            original: it.duration,
            xfade: Tick::ZERO,
            pieces: vec![filmcraft_render::remix::TickPiece { src: it.source_in, len: it.duration }],
        };
        remix.store(&mut it);
        app.session.source(it.item).expect("the media");
        for _ in 0..3 {
            app.tl.peaks.effects.pump(&ctx);
            app.tl.peaks.effects.request(&app, &ctx, (sequence, (48_000, 2)), &it);
        }
        let waves = &app.tl.peaks.effects;
        assert!(waves.shown.get(&it.id).is_some_and(|wave| !wave.has_room()), "a wave, and nothing past it");
        assert!(waves.watched.lock().unwrap().get(&it.id).is_some_and(|watch| watch.room_sent.is_none()));
    }

    /// Over the budget the waves out of sight go; those on show stay, however much they take.
    #[test]
    fn waves_out_of_sight_are_dropped_over_the_budget() {
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(std::sync::Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let mut waves = EffectWaves::default();
        let it = clip();
        for id in 0..4 {
            waves.shown.insert(ClipId(id), Arc::new(wave(TrackItem { id: ClipId(id), ..it.clone() }, 1_000)));
        }
        let one = waves.shown[&ClipId(0)].peaks.bytes();
        let watch = Watch {
            clip: it.clone(),
            revision: 0,
            played: (48_000, 2),
            sound: 0,
            key: 1,
            since: 0.0,
            sent: None,
            failed: false,
            recoveries: 0,
            room_sent: None,
            asked: 1,
            lent: None,
            part: Part::default(),
            room_part: Part::default(),
        };
        waves.watched.get_mut().unwrap().insert(ClipId(2), watch);
        waves.pump_to(&ctx, 2 * one);
        assert_eq!(waves.shown.len(), 2);
        assert!(waves.shown.contains_key(&ClipId(2)), "the one on show stays");
        waves.pump_to(&ctx, 0);
        assert_eq!(waves.shown.keys().copied().collect::<Vec<_>>(), [ClipId(2)]);
        // a wave two clips have takes its memory once
        let both = Arc::clone(&waves.shown[&ClipId(2)]);
        waves.shown.insert(ClipId(5), both);
        waves.pump_to(&ctx, one);
        assert_eq!(waves.shown.len(), 2);
    }
}
