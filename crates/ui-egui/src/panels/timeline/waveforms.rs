use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use craft::host::queue::{JobQueue, Priority, QueueOptions};
use craft::host::{Host, Wake};
use craft::timeline::TimeView;
use craft::timeline::ui::ClipFace;
use craft::ui::primitives::ContentPainterCx;
use egui::{Color32, Rect, Shape, pos2};

use filmcraft_engine::{MediaPool, peak_cache};
use filmcraft_project::multicam::MulticamAudio;
use filmcraft_project::{ClipId, TrackItem};
use filmcraft_time::{Tick, TimeRange};

use super::effect_waves::{EffectWaves, Shown, Wave};
use super::waveform_samples::{CLOSE, SampleCache, Samples};
use super::{FilmcraftApp, ItemId, PeakKey};

/// A job queue on the context host's job runner, built by the pump (`ready`) because the painter, which only submits
/// through `&self`, has no `&mut` to build it with. A job repaints through its own [`Repaint`], so no context is kept.
pub(super) struct Lane<K, R> {
    queue: OnceLock<JobQueue<K, R>>,
}

impl<K, R> Default for Lane<K, R> {
    fn default() -> Self {
        Lane { queue: OnceLock::new() }
    }
}

/// Repaints its context when a job drops it, which the job does as it ends. Made for a job that is submitted in the same
/// pass.
pub(super) struct Repaint(egui::Context);

impl Repaint {
    /// A guard that repaints `ctx`.
    pub(super) fn of(ctx: &egui::Context) -> Self {
        // without threads (wasm32) a pass runs the job, so one has to follow; the job's own repaint brings the next
        #[cfg(target_arch = "wasm32")]
        ctx.request_repaint();
        Repaint(ctx.clone())
    }
}

impl Drop for Repaint {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

impl<K: Clone + Eq + std::hash::Hash + Send + 'static, R: Send + 'static> Lane<K, R> {
    /// The queue, built now from the host of `ctx` if it was not; `None` while the context has no host.
    pub(super) fn ready(&self, ctx: &egui::Context) -> Option<&JobQueue<K, R>> {
        self.ready_with(ctx, QueueOptions::default_lanes())
    }

    /// [`ready`](Self::ready) for a queue that runs at most `lanes` jobs at once.
    pub(super) fn ready_with(&self, ctx: &egui::Context, lanes: usize) -> Option<&JobQueue<K, R>> {
        if let Some(queue) = self.queue.get() {
            return Some(queue);
        }
        let host = Host::try_of_ctx(ctx)?;
        let options = QueueOptions { lanes: lanes.min(QueueOptions::default_lanes()), ..QueueOptions::default() };
        Some(self.queue.get_or_init(|| JobQueue::new(host.jobs_shared().clone(), Wake::new(|| {}), options)))
    }

    /// The queue, once a pump has built it.
    pub(super) fn existing(&self) -> Option<&JobQueue<K, R>> {
        self.queue.get()
    }

    /// Whether nothing waits, runs or has finished unread.
    pub(super) fn idle(&self) -> bool {
        self.existing().is_none_or(|q| {
            let c = q.counts();
            c.queued + c.running + c.finished == 0
        })
    }
}

/// The channels of its source a clip plays, when they are not all of them: its waveform averages these alone. At most
/// six, in order, each once; the places left over hold [`u16::MAX`], which is no channel's index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Picked([u16; 6]);

impl Picked {
    /// What `it` plays of a source of `available` channels on a track of `width` channels, by the mixer's rule; `None`
    /// when that is every channel of the source.
    fn of(it: &TrackItem, available: usize, width: usize) -> Option<Self> {
        let played = filmcraft_render::audio::played_channels(it, available, width);
        if played.is_empty() || played.iter().copied().eq(0..available) {
            return None;
        }
        let mut list = [u16::MAX; 6];
        for (slot, channel) in list.iter_mut().zip(played) {
            *slot = u16::try_from(channel).unwrap_or(u16::MAX);
        }
        Some(Picked(list))
    }

    pub(super) fn channels(self) -> impl Iterator<Item = usize> {
        self.0.into_iter().filter(|c| *c != u16::MAX).map(usize::from)
    }

    /// The picked channels of a buffer that was read, by the mixer's rule
    /// ([`filmcraft_render::audio::source_pair`]): one the buffer does not have (a proxy with
    /// fewer channels than its original) is its channel 0, and each is taken once.
    pub(super) fn of_buffer(self, buffer: &[Vec<f32>]) -> Vec<&[f32]> {
        let mut list: Vec<usize> = self.channels().map(|c| if c < buffer.len() { c } else { 0 }).collect();
        list.sort_unstable();
        list.dedup();
        list.into_iter().filter_map(|c| buffer.get(c).map(Vec::as_slice)).collect()
    }
}

/// [`Picked::of`] the clip `it`; `None` for a nested sequence too, whose mix is heard as it is.
pub(super) fn picked(app: &FilmcraftApp, it: &TrackItem, width: usize) -> Option<Picked> {
    let project = &app.session.project;
    if project.sequence(it.item).is_some() {
        return None;
    }
    let (_, media, _) = project.resolve_media(it.item)?;
    Picked::of(it, media.info.audio_streams.get(it.audio_stream)?.channels as usize, width)
}

/// The channels `picked` names, as the media cache spells them: none for all of the stream's.
fn channels_of(picked: Option<Picked>) -> Vec<u16> {
    picked.iter().flat_map(|p| p.channels()).filter_map(|c| u16::try_from(c).ok()).collect()
}

/// What one peak list is of: an audio stream of an item, and the channels averaged when they are not all of it.
pub(super) type ListKey = (PeakKey, Option<Picked>);

/// One cached peak list with the largest peak in it, found once when the list arrives: scanning the whole list per clip
/// per frame cost more than drawing. `identity` is the media source the list was scanned from (None for a nested
/// sequence's mix, whose `made_from` content key binds it instead, and for a clip's sound after its effects).
pub(super) struct Peaks {
    list: Arc<Vec<(f32, f32)>>,
    /// The lowest and highest of every [`COARSE`] peaks of `list`, for a column that stands for many of them.
    coarse: Vec<(f32, f32)>,
    max: f32,
    identity: Option<ScanIdentity>,
    /// The channels averaged, when not all of the source's.
    picked: Option<Picked>,
}

impl Peaks {
    pub(super) fn new(list: Vec<(f32, f32)>) -> Self {
        let max = list.iter().fold(0f32, |m, (a, b)| m.max(a.abs()).max(b.abs()));
        let coarse = list.chunks(COARSE).map(|peaks| peaks.iter().fold((0.0, 0.0), |(l, h): (f32, f32), (lo, hi)| (l.min(*lo), h.max(*hi)))).collect();
        Peaks { list: Arc::new(list), coarse, max, identity: None, picked: None }
    }

    /// The memory its lists take.
    pub(super) fn bytes(&self) -> usize {
        size_of_val(&self.list[..]) + size_of_val(&self.coarse[..])
    }

    /// The lowest and highest level between the positions `from` and `to` (seconds into the sound, either way round).
    fn span(&self, from: f64, to: f64) -> (f32, f32) {
        span_coarse(&self.list, &self.coarse, from * PEAKS_PER_SECOND, to * PEAKS_PER_SECOND)
    }
}

/// The grid of every peak list.
const PEAKS_PER_SECOND: f64 = 48_000.0 / 256.0;

/// How many peaks one entry of [`Peaks::coarse`] stands for.
const COARSE: usize = 64;

/// How many sounds opened in a monitor are read at once, beside those of the Timeline.
const ASKED_LANES: usize = 3;

/// How often a monitor looks at what a read has made so far.
const LOOK: std::time::Duration = std::time::Duration::from_millis(33);

/// What the job of one key has done so far, shared with it.
#[derive(Default)]
struct Progress {
    /// The job runs: it no longer waits for a free lane.
    begun: AtomicBool,
    /// The job is to end where it is, keeping what it read ([`PeakJobResult::Retry`]).
    stop: AtomicBool,
    /// The peaks from the start of the sound on that are known.
    list: Mutex<Vec<(f32, f32)>>,
}

impl Progress {
    /// Takes `peaks`, all of the sound read so far. Returns whether the job is to read on.
    fn made(&self, peaks: &[(f32, f32)]) -> bool {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(new) = peaks.get(list.len()..) {
            list.extend_from_slice(new);
        }
        !self.stop.load(Ordering::Relaxed)
    }
}

/// The media item `item` is read from and the file (or generator) it names: what [`ScanIdentity::same_media`] compares,
/// known without opening the file.
fn media_of(app: &FilmcraftApp, item: ItemId) -> Option<(ItemId, String)> {
    app.session.project.resolve_media(item).map(|(root, m, _)| (root, format!("{:?}", m.media)))
}

/// What a peak job made. `from` is the content key of a nested sequence's sound the list was mixed from.
struct Made {
    list: Vec<(f32, f32)>,
    from: Option<u64>,
    identity: Option<ScanIdentity>,
}

/// The effective source a waveform scan reads: the file supplying its audio (from the one lookup that opened the
/// source, so a proxy that opened late is never paired with the original's samples), the pool's content key (its
/// generation and the clip's content, which move when the pool replaces a source or the item is relinked), and the
/// item's records of its file and proxy. A relink to another file changes it even at the same duration and size, so
/// a scan deferred on the old file never resumes into the new one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ScanIdentity {
    audio: String,
    picture: u64,
    root: ItemId,
    media: String,
    offline: bool,
    identity: Option<filmcraft_project::MediaIdentity>,
    last_read: Option<filmcraft_project::FileRecord>,
    proxy: Option<String>,
    proxy_made_from: Option<filmcraft_project::FileRecord>,
    duration: i64,
    file_size: Option<u64>,
}

impl ScanIdentity {
    /// Whether `other` reads the same file (or generator) of the same media item, perhaps as it is after a change on disk
    /// or through a proxy: the waveform made from the one stands for the other until its own is made.
    fn same_media(&self, other: &Self) -> bool {
        (self.root, &self.media) == (other.root, &other.media)
    }

    #[cfg(test)]
    fn for_test(audio: &str) -> Self {
        ScanIdentity {
            audio: audio.into(),
            picture: 0,
            root: ItemId(0),
            media: format!("File {{ path: {audio:?} }}"),
            offline: false,
            identity: None,
            last_read: None,
            proxy: None,
            proxy_made_from: None,
            duration: 0,
            file_size: None,
        }
    }
}

/// [`ScanIdentity`] of `item`, whose audio the lookup that opened its source named `audio`.
fn scan_identity(app: &FilmcraftApp, item: ItemId, audio: String) -> ScanIdentity {
    // without the recoveries of a linked composition: a picture that reads again leaves its sound as it was
    let picture = app.session.media.content_key(&app.session.project, item).unwrap_or(0);
    match app.session.project.resolve_media(item) {
        Some((root, m, _)) => ScanIdentity {
            audio,
            picture,
            root,
            media: format!("{:?}", m.media),
            offline: m.offline,
            identity: m.identity,
            last_read: m.last_read.clone(),
            proxy: m.proxy.as_ref().map(|p| format!("{p:?}")),
            proxy_made_from: m.proxy_made_from.clone(),
            duration: m.info.duration.0,
            file_size: m.info.file_size,
        },
        None => ScanIdentity {
            audio,
            picture,
            root: item,
            media: String::new(),
            offline: false,
            identity: None,
            last_read: None,
            proxy: None,
            proxy_made_from: None,
            duration: 0,
            file_size: None,
        },
    }
}

/// When to read again a linked sound that failed: its link may read again while no picture fails, so no recovery is
/// counted. Those who find such a failure on show [`Self::want`] it; [`Self::tick`] then moves after a growing wait.
#[derive(Default)]
pub(super) struct LinkRetry {
    wanted: AtomicBool,
    tick: u64,
    due: Option<f64>,
    wait: f64,
    /// When `tick` last moved.
    moved: f64,
    /// The pool's changes and recoveries, as last seen: one starts the wait over.
    seen: u64,
}

impl LinkRetry {
    pub(super) fn tick(&self) -> u64 {
        self.tick
    }

    pub(super) fn want(&self) {
        self.wanted.store(true, Ordering::Relaxed);
    }

    fn pump(&mut self, ctx: &egui::Context, changes: u64) {
        if changes != self.seen {
            (self.seen, self.wait, self.due) = (changes, 0.0, None);
        }
        let now = ctx.input(|i| i.time);
        if self.due.is_some_and(|due| now >= due) {
            (self.tick, self.due, self.moved) = (self.tick + 1, None, now);
        }
        if self.wanted.swap(false, Ordering::Relaxed) && self.due.is_none() {
            // a retry that nothing asked to repeat for a minute healed: the next failure starts over
            if now - self.moved > 60.0 {
                self.wait = 0.0;
            }
            // up to minutes: a nest is mixed whole to try one link again
            self.wait = (self.wait * 2.0).clamp(2.0, 300.0);
            self.due = Some(now + self.wait);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(self.wait));
        }
    }
}

/// The cached waveform peaks of the Timeline's clips.
#[derive(Default)]
pub struct PeakCache {
    shown: HashMap<ListKey, Peaks>,
    /// The content key each nested sequence's shown peaks were mixed from.
    made_from: HashMap<ListKey, u64>,
    /// The content key of each nested sequence's sound, with the session revision it was worked out for: working it
    /// out walks the whole sequence, so it is kept until the revision changes.
    seen: Mutex<HashMap<ItemId, (u64, u64)>>,
    /// Media keys whose scan failed (a missing stream, a corrupt packet) and the source it
    /// failed on: settled for that source until `forget` so a permanently failing source is
    /// not rescanned every pass, without settling the item for a source it was relinked to.
    failed: HashMap<ListKey, Option<ScanIdentity>>,
    /// What each key's last job was sent at, besides the source: a nested sequence's content key (0 for media), and
    /// how often a linked composition had read again. A failed one is tried again when this moves.
    tried: Mutex<HashMap<ListKey, (u64, u64)>>,
    /// Media keys whose scan deferred because data is still loading: the source deferred on,
    /// the peaks made so far and the next unread sample, retained privately so the retry
    /// resumes there instead of restarting at sample zero (which, past the reader's cache,
    /// may never complete). Never shown; dropped on completion, failure, `forget`, or when
    /// the item's effective source changes (a relink must not splice the old prefix onto the
    /// new file).
    partial: HashMap<ListKey, (ScanIdentity, usize, Vec<(f32, f32)>)>,
    lane: Lane<ListKey, PeakJobResult>,
    /// The reads of a clip opened in a monitor. They have lanes of their own, or the clip would wait until the Timeline
    /// has read its long recordings.
    asked: Lane<ListKey, PeakJobResult>,
    /// How far the last job sent for each key is, and the media it reads ([`media_of`]), until its result is taken.
    progress: Mutex<HashMap<ListKey, ((ItemId, String), Arc<Progress>)>>,
    /// The items whose sound is read again whatever the media cache holds (Generate Audio Waveform).
    anew: HashSet<ItemId>,
    /// The keys of those items whose sound has been read again since: their later reads take the media cache, which
    /// that read filled.
    read_anew: HashSet<ListKey>,
    /// The waveform colour found for each clip colour ([`ink`]): the search is the same for every clip of a label.
    inks: Mutex<HashMap<Color32, Color32>>,
    pub(super) retry: LinkRetry,
    /// The samples of the sounds shown at a close zoom.
    pub(super) samples: SampleCache,
    /// The peaks of clips whose effects change their sound.
    pub(super) effects: EffectWaves,
}

impl PeakCache {
    /// The cached peak list of `key`, of every channel of the stream.
    pub fn get(&self, key: PeakKey) -> Option<Arc<Vec<(f32, f32)>>> {
        self.shown.get(&(key, None)).map(|p| p.list.clone())
    }

    /// The peaks on show of `clip` after its audio effects, `None` while its source's stand for it.
    pub fn effect_peaks(&self, clip: ClipId) -> Option<Arc<Vec<(f32, f32)>>> {
        self.effects.peaks(clip).map(|p| p.list.clone())
    }

    /// How many times the sound of a clip was sent to be read through its effects.
    pub fn effect_jobs(&self) -> u64 {
        self.effects.sent()
    }

    /// Whether the clips last painted show their sound as it is now, or have no job left that would bring it.
    pub fn effects_settled(&self) -> bool {
        self.effects.settled()
    }

    /// Whether a media scan for `key` failed and settled on this source: no further job is
    /// submitted for it until `forget` (the user's regeneration) clears the settlement, or
    /// the item's effective source changes.
    fn scan_settled(&self, key: ListKey, identity: &ScanIdentity) -> bool {
        self.failed.get(&key).is_some_and(|bound| bound.as_ref() == Some(identity))
    }

    /// Whether a read of `key` may take its peaks from the media cache: not while the read Generate Audio Waveform
    /// asked for is still to be made.
    fn reuses(&self, key: ListKey) -> bool {
        !self.anew.contains(&key.0.0) || self.read_anew.contains(&key)
    }

    /// Takes the finished jobs into the cache, those of the keys `keep` names; the others' results are dropped.
    fn take_finished(&mut self, keep: impl Fn(ListKey) -> bool) {
        let PeakCache { shown, made_from, failed, partial, lane, asked, progress, anew, read_anew, .. } = self;
        let progress = progress.get_mut().unwrap_or_else(|e| e.into_inner());
        while let Some(done) = [&*lane, &*asked].into_iter().find_map(|lane| lane.existing()?.try_recv()) {
            if keep(done.key) {
                if !matches!(done.result, PeakJobResult::Opened | PeakJobResult::Retry { .. }) {
                    progress.remove(&done.key);
                }
                // a read that failed or waits for its data has not read the sound anew
                if anew.contains(&done.key.0.0) && matches!(done.result, PeakJobResult::Made(_)) {
                    read_anew.insert(done.key);
                }
                take(shown, made_from, failed, partial, done.key, done.result);
            }
        }
    }

    /// Drops one item's peaks and samples, and the jobs still making them: those waiting or running, and those that
    /// finished but were not taken yet, which the next pump would otherwise put back on show. Its peaks are then made
    /// from its sound, not from the media cache.
    pub fn forget(&mut self, item: ItemId) {
        self.anew.insert(item);
        self.read_anew.retain(|key| key.0.0 != item);
        self.samples.forget(item);
        self.effects.forget(item);
        for queue in [&self.lane, &self.asked].into_iter().filter_map(|lane| lane.existing()) {
            queue.reprioritize(|key, priority| (key.0.0 != item).then_some(priority));
        }
        self.take_finished(|key| key.0.0 != item);
        self.progress.get_mut().unwrap_or_else(|e| e.into_inner()).retain(|key, _| key.0.0 != item);
        let PeakCache { shown, made_from, seen, failed, partial, .. } = self;
        shown.retain(|key, _| key.0.0 != item);
        made_from.retain(|key, _| key.0.0 != item);
        seen.get_mut().unwrap_or_else(|e| e.into_inner()).remove(&item);
        // Jobs drained above may have recorded failures for other items; this item's own
        // failure settles are dropped so Generate Audio Waveform retries it.
        failed.retain(|key, _| key.0.0 != item);
        partial.retain(|key, _| key.0.0 != item);
    }

    /// Moves when a failed linked sound of a nest, or of its samples, is worth another read.
    pub(super) fn retry_signal(&self, app: &FilmcraftApp) -> u64 {
        app.session.media.source_changes().wrapping_add(app.session.media.link_recoveries()).wrapping_add(self.retry.tick)
    }

    /// Drops every cached peak list. Jobs still running finish into the dropped queue and are discarded.
    pub fn clear(&mut self) {
        *self = PeakCache::default();
    }

    /// The peaks of audio stream `stream` of `item`, submitting the job that makes them when none shows or runs. `ctx`
    /// is what a finished job wakes.
    pub(super) fn request(&self, app: &FilmcraftApp, ctx: Option<&egui::Context>, item: ItemId, stream: usize) -> Option<Arc<Vec<(f32, f32)>>> {
        self.peaks_for(app, ctx, item, stream, None).map(|p| p.list.clone())
    }

    /// [`request`](Self::request) with the list's largest peak, for the painter, of the channels `picked` alone.
    pub(super) fn peaks_for(&self, app: &FilmcraftApp, ctx: Option<&egui::Context>, item: ItemId, stream: usize, picked: Option<Picked>) -> Option<&Peaks> {
        if let Some(sequence) = app.session.project.sequence(item) {
            // only a multi-camera source can be heard in more ways than one
            return self.request_sequence(app, ctx, item, if sequence.multicam.is_some() { stream } else { 0 });
        }
        self.media_peaks(app, ctx, ((item, stream), picked), false)
    }

    /// [`peaks_for`](Self::peaks_for) of an item that is no sequence. `asked`: a monitor shows it, so its read does not
    /// wait for those of the Timeline.
    fn media_peaks(&self, app: &FilmcraftApp, ctx: Option<&egui::Context>, key: ListKey, asked: bool) -> Option<&Peaks> {
        let ((item, stream), picked) = key;
        // Opening a file can take seconds: a job does it, and the passes until then show what is known of the same file.
        // Without threads (wasm32) a job would run in the pass all the same.
        let is_open = || cfg!(target_arch = "wasm32") || app.session.media.is_open(&app.session.project, item);
        if !is_open() {
            self.open(app, ctx, key, asked);
            // a host that runs its jobs as they are sent has opened it by now
            if !is_open() {
                let media = media_of(app, item)?;
                return self.shown.get(&key).filter(|p| p.identity.as_ref().is_some_and(|made| (made.root, &made.media) == (media.0, &media.1)));
            }
        }
        // The source and the identity of the file supplying its audio, from one lookup: shown
        // peaks, a settlement and a retained prefix bind to it, so relinking the item to
        // another file (same duration and size, say) shows none of the old file's peaks and
        // resumes no scan into the new file. A queued job's result is likewise bound when it
        // is taken, and validated here on the next pass if a relink raced it.
        // No source: show nothing, though the peaks cached for the old source stay cached (a
        // relink to an unavailable source must not leave the previous file's waveform on
        // screen), and try again on a later pass instead of leaving the item pending forever.
        let (src, audio) = app.session.source_and_audio_path(item)?;
        let identity = scan_identity(app, item, audio);
        let have = self.shown.get(&key);
        if have.is_some_and(|p| p.identity.as_ref() == Some(&identity)) {
            return have;
        }
        let linked = MediaPool::names_link(&app.session.project, item);
        let at = (0, app.session.media.recoveries_of(identity.root) + if linked { self.retry.tick } else { 0 });
        let moved = self.tried.lock().unwrap_or_else(|e| e.into_inner()).get(&key).is_some_and(|tried| *tried != at);
        if self.scan_settled(key, &identity) && !moved {
            if linked {
                self.retry.want();
            }
            return None;
        }
        // The same file read again after it changed on disk (or through a proxy): its list is made again, and until it is
        // here the old one stays on show, as a nested sequence's does.
        let have = have.filter(|p| p.identity.as_ref().is_some_and(|made| made.same_media(&identity)));
        let Some((queue, progress)) = self.job(app, key, asked) else { return have };
        let dur = src.info().duration;
        let wake = ctx.map(Repaint::of);
        let resume = retained_resume(&self.partial, key, &identity);
        // the offline slate's silence is not the file's sound
        let request = if src.is_offline_slate() { None } else { app.session.peak_request(item, stream, &src) };
        self.tried.lock().unwrap_or_else(|e| e.into_inner()).insert(key, at);
        let request = request.map(|request| peak_cache::Request { channels: channels_of(picked), ..request });
        let (reuse, services) = (self.reuses(key), app.session.services.clone());
        queue.submit(key, Priority::VISIBLE, move |_| {
            let _wake = wake;
            progress.begun.store(true, Ordering::Relaxed);
            let read = || first_peaks(&*src, stream, picked, dur, MAX_PEAKS, resume, &|peaks| progress.made(peaks));
            match cached_peaks(request.as_ref(), reuse, &*services, read_whole(dur, MAX_PEAKS), read) {
                ScanResult::Made(list) => PeakJobResult::Made(Made { list, from: None, identity: Some(identity) }),
                ScanResult::Retry { peaks, next } => PeakJobResult::Retry { identity, peaks, next },
                ScanResult::Failed => PeakJobResult::Failed { identity: Some(identity) },
            }
        });
        have
    }

    /// The queue for a new job of `key`, and what the job tells its progress to; `None` while one is on its way (or before
    /// the first pump). A clip a monitor asks for takes the place of the Timeline's job of it that still waits, and of
    /// the other clips' reads the monitors had asked for: those stop, to go on from there when they are asked for again.
    fn job(&self, app: &FilmcraftApp, key: ListKey, asked: bool) -> Option<(&JobQueue<ListKey, PeakJobResult>, Arc<Progress>)> {
        let (timeline, monitors) = (self.lane.existing()?, self.asked.existing()?);
        let media = media_of(app, key.0.0)?;
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        let begun = progress.get(&key).is_some_and(|(_, last)| last.begun.load(Ordering::Relaxed));
        if monitors.contains(&key) || (timeline.contains(&key) && (!asked || begun)) {
            return None;
        }
        if asked {
            timeline.reprioritize(|waiting, priority| (*waiting != key).then_some(priority));
            for (_, (_, other)) in progress.iter().filter(|(other, _)| **other != key && monitors.contains(other)) {
                other.stop.store(true, Ordering::Relaxed);
            }
        }
        // what is known of the sound already (from the media cache, while its file was opened) stays on show
        let list = progress.remove(&key).filter(|(last, _)| *last == media).map(|(_, last)| last.list.lock().unwrap_or_else(|e| e.into_inner()).clone());
        let new = Arc::new(Progress { list: Mutex::new(list.unwrap_or_default()), ..Default::default() });
        progress.insert(key, (media, new.clone()));
        Some((if asked { monitors } else { timeline }, new))
    }

    /// Opens the file of `key`'s item in a job, for the next pass to read its sound. The waveform the media cache holds
    /// for the file as the project last read it is known before that.
    fn open(&self, app: &FilmcraftApp, ctx: Option<&egui::Context>, key: ListKey, asked: bool) {
        let Some((queue, progress)) = self.job(app, key, asked) else { return };
        let ((item, stream), picked) = key;
        let kept = app.session.peak_request_unopened(item, stream).filter(|_| self.reuses(key));
        let kept = kept.map(|request| peak_cache::Request { channels: channels_of(picked), ..request });
        let (project, media, services) = (app.session.project.clone(), app.session.media.clone(), app.session.services.clone());
        let wake = ctx.map(Repaint::of);
        queue.submit(key, Priority::VISIBLE, move |_| {
            let _wake = wake;
            progress.begun.store(true, Ordering::Relaxed);
            let kept = kept.and_then(|request| peak_cache::load(&request.cache, &request.key(&*services)?));
            progress.made(&kept.unwrap_or_default());
            media.source_for(&project, item, &*services);
            PeakJobResult::Opened
        });
    }

    /// The peaks of `key` that are known while its waveform is made: from the start of the sound as far as it is read.
    fn so_far(&self, app: &FilmcraftApp, key: ListKey) -> Option<Arc<Vec<(f32, f32)>>> {
        let progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        let (media, last) = progress.get(&key)?;
        let list = last.list.lock().unwrap_or_else(|e| e.into_inner());
        (!list.is_empty() && media_of(app, key.0.0).as_ref() == Some(media)).then(|| Arc::new(list.clone()))
    }

    /// The pool's generation of the source `item` is read from, a subclip through the media it ends in.
    pub(super) fn source_generation(&self, app: &FilmcraftApp, item: ItemId) -> u64 {
        let owner = app.session.project.resolve_media(item).map_or(item, |(owner, _, _)| owner);
        app.session.media.source_generation(owner)
    }

    /// The waveform colour on a clip of colour `fill` ([`ink`]), found once for each colour.
    fn ink(&self, fill: Color32) -> Color32 {
        let mut inks = self.inks.lock().unwrap_or_else(|e| e.into_inner());
        // clips have one of a few label colours; a guard against a colour that changes all the time
        if inks.len() > 256 {
            inks.clear();
        }
        *inks.entry(fill).or_insert_with(|| ink(fill))
    }

    /// The content key of a nested sequence's sound, as it is now.
    pub(super) fn sequence_content(&self, app: &FilmcraftApp, item: ItemId) -> u64 {
        let revision = app.session.revision;
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        match seen.get(&item) {
            Some(&(rev, key)) if rev == revision => key,
            _ => {
                let key = sequence_audio_key(&app.session.project, item);
                seen.insert(item, (revision, key));
                key
            }
        }
    }

    /// Peaks of a nested sequence's mix as [`heard`] in the way `stream` names, in the same form as a media item's. They are mixed in the background, and again
    /// whenever the sequence's sound changes; until the new ones are ready the old ones stay on show, and until a camera
    /// not heard before has its own, those of another one. Stream 0, the whole source as the monitors play it, is never
    /// stood in for by a camera's.
    fn request_sequence(&self, app: &FilmcraftApp, ctx: Option<&egui::Context>, item: ItemId, stream: usize) -> Option<&Peaks> {
        let content = self.sequence_content(app, item);
        let key = ((item, stream), None);
        let own = self.shown.get(&key);
        if own.is_some() && self.made_from.get(&key) == Some(&content) {
            return own;
        }
        let other = || self.shown.iter().filter(|(other, _)| other.0.0 == item).min_by_key(|(other, _)| other.0.1).map(|(_, peaks)| peaks);
        let have = own.or_else(|| if stream == 0 { None } else { other() });
        let Some(queue) = self.lane.existing() else { return have };
        if queue.contains(&key) {
            return have;
        }
        // a mix that failed is made again when the sequence's sound changes, or a linked composition may read again
        let at = (content, self.retry_signal(app));
        {
            let mut tried = self.tried.lock().unwrap_or_else(|e| e.into_inner());
            if self.failed.get(&key) == Some(&None) && tried.get(&key) == Some(&at) {
                self.retry.want();
                return have;
            }
            tried.insert(key, at);
        }
        let project = app.session.project.clone();
        // a failed read of a linked composition is heard as silence: watched, so that it is not drawn as such
        let provider = app.session.media.provider(project.clone(), app.session.services.clone()).stop_on_failed_links(Default::default());
        let wake = ctx.map(Repaint::of);
        queue.submit(key, Priority::VISIBLE, move |_| {
            let _wake = wake;
            let Some(seq) = project.sequence(item) else { return PeakJobResult::Failed { identity: None } };
            let seq = &*heard(seq, stream);
            let sr = seq.settings.sample_rate.max(1);
            let samples = seq.duration().to_units_floor(i64::from(sr)).max(0);
            let list = grid_peaks(sr, samples, |start, n| {
                let buf = filmcraft_render::audio::mix_for_waveform(&project, seq, start, n, &provider);
                (!buf.channels.is_empty()).then_some(buf.channels)
            });
            match list {
                Some(list) if provider.link_failure().is_none() => PeakJobResult::Made(Made { list, from: Some(content), identity: None }),
                Some(list) => PeakJobResult::Partial(list),
                None => PeakJobResult::Failed { identity: None },
            }
        });
        have
    }
}

/// Which list of peaks stands for the sound of `it`, as the stream [`PeakCache::peaks_for`] takes: the clip's audio
/// stream, and for a clip of a multi-camera source one number for each way the source can be heard by it. Only a source
/// that switches audio is heard by the clip's angle; one that plays its first camera or all of them sounds the same in
/// every clip.
pub(super) fn stream_of(project: &filmcraft_project::Project, it: &TrackItem) -> usize {
    let Some(source) = project.sequence(it.item) else { return it.audio_stream };
    let Some(cameras) = &source.multicam else { return 0 };
    if cameras.audio != MulticamAudio::SwitchAudio {
        return 1;
    }
    // an angle that is no camera plays the audio-only sources alone: one number for all of those
    it.multicam_angle(source).or_else(|| cameras.first_video_angle()).map_or(1, |angle| angle.min(cameras.cameras.len()) + 2)
}

/// The nested sequence `source` as a clip whose [`stream_of`] is `stream` hears it: a multi-camera source plays the
/// cameras of its audio setting, as the mixer does. Stream 0 is the sequence as it is.
pub(super) fn heard(source: &filmcraft_project::Sequence, stream: usize) -> std::borrow::Cow<'_, filmcraft_project::Sequence> {
    if stream == 0 || source.multicam.is_none() {
        std::borrow::Cow::Borrowed(source)
    } else {
        std::borrow::Cow::Owned(source.with_angle_audio(stream.checked_sub(2)))
    }
}

/// Takes the finished peak jobs into the cache; once per pass before the Timeline is shown (`clips::pump`).
pub(super) fn pump_peaks(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let changes = app.session.media.source_changes().wrapping_add(app.session.media.link_recoveries());
    app.tl.peaks.retry.pump(ctx, changes);
    let peaks = &mut app.tl.peaks;
    let (Some(_queue), Some(_asked)) = (peaks.lane.ready(ctx), peaks.asked.ready_with(ctx, ASKED_LANES)) else { return };
    // without threads (wasm32) the queues run nothing by themselves: one job a pass
    #[cfg(target_arch = "wasm32")]
    if _asked.run_inline(1) == 0 {
        _queue.run_inline(1);
    }
    peaks.take_finished(|_| true);
}

/// What a peak job ended with: an open file, whose sound the next pass sends another job to read; peaks to cache; a
/// retryable read that must not settle (media data still loading — retry when it has arrived — or a read stopped for
/// another clip's), carrying the source it deferred on, the peaks made so far and the next unread sample so the retry
/// resumes there; or a settled failure on the source it failed on. A nested sequence's job carries no source
/// identity (`None`): its content key binds it instead.
enum PeakJobResult {
    Opened,
    Made(Made),
    Retry {
        identity: ScanIdentity,
        peaks: Vec<(f32, f32)>,
        next: usize,
    },
    Failed {
        identity: Option<ScanIdentity>,
    },
    /// A nested sequence's mix in which a linked composition could not be read, made again like a failed one. When it
    /// fails again it goes on show, flat where it failed, so that the rest of the sound can be seen.
    Partial(Vec<(f32, f32)>),
}

/// The retained progress of `key` to resume a scan on `identity` from: only a prefix made
/// from that very source. A prefix from another (the item was relinked since) is not resumed.
fn retained_resume(
    partial: &HashMap<ListKey, (ScanIdentity, usize, Vec<(f32, f32)>)>,
    key: ListKey,
    identity: &ScanIdentity,
) -> Option<(usize, Vec<(f32, f32)>)> {
    partial.get(&key).filter(|(bound, _, _)| bound == identity).map(|(_, next, peaks)| (*next, peaks.clone()))
}

/// Puts a finished peak job's list on show. A retryable job leaves the key unsettled and
/// retains its progress privately in `partial` (never shown), bound to the source it deferred
/// on; a permanent failure settles its key for that source in `failed` so the media path
/// does not resubmit it every pass; a success clears both the settlement and any retained
/// progress. A result queued before a relink keeps its old identity here: the next request
/// for the item validates it against the current source and rescans rather than showing it.
fn take(
    shown: &mut HashMap<ListKey, Peaks>,
    made_from: &mut HashMap<ListKey, u64>,
    failed: &mut HashMap<ListKey, Option<ScanIdentity>>,
    partial: &mut HashMap<ListKey, (ScanIdentity, usize, Vec<(f32, f32)>)>,
    key: ListKey,
    made: PeakJobResult,
) {
    let made = match made {
        PeakJobResult::Opened => return,
        PeakJobResult::Retry { identity, peaks, next } => {
            partial.insert(key, (identity, next, peaks));
            return;
        }
        PeakJobResult::Failed { identity } => {
            partial.remove(&key);
            failed.insert(key, identity);
            return;
        }
        PeakJobResult::Partial(list) => {
            // not at the first failure, which may be over by the next read: a silent stretch would say the sound is that
            if failed.insert(key, None).is_some() {
                shown.insert(key, Peaks { identity: None, picked: key.1, ..Peaks::new(list) });
                made_from.remove(&key);
            }
            return;
        }
        PeakJobResult::Made(made) => made,
    };
    failed.remove(&key);
    partial.remove(&key);
    shown.insert(key, Peaks { identity: made.identity, picked: key.1, ..Peaks::new(made.list) });
    if let Some(from) = made.from {
        made_from.insert(key, from);
    }
}

/// One mesh per visible clip. The timeline pump evicts entries unused in the previous pass.
/// Weak identities distinguish edits, undo and regenerated peaks without retaining either source.
pub(super) type Meshes = HashMap<(Option<ItemId>, ClipId), CachedMesh>;

pub(super) struct CachedMesh {
    project: Weak<filmcraft_project::Project>,
    peaks: Weak<Vec<(f32, f32)>>,
    /// The peaks of the clip's sound after its effects, when it was drawn from them, and whether those past its edges
    /// were there.
    effects: Option<(Weak<Vec<(f32, f32)>>, bool)>,
    /// [`Sound::shaped`] then: it puts the level effects on what is drawn also while there are no such peaks.
    shaped: bool,
    style: Waveform,
    shape: Shape,
    pub(super) used: bool,
}

/// What a clip's waveform is drawn from: the peaks of its source, and of its sound after its audio effects.
#[derive(Clone, Copy)]
pub(super) struct Sound<'a> {
    pub(super) peaks: &'a Peaks,
    pub(super) effects: Option<Shown<'a>>,
    /// Whether the waveform shows what the clip's audio effects do. Until their peaks are of the clip as it is now, the
    /// effects that only change its level are put on what is drawn, so a drag of one shows at once.
    pub(super) shaped: bool,
}

/// Where and how a waveform is drawn. Its columns, one a device pixel, are counted from the clip's head, so a scroll moves
/// the shape without reshaping it.
#[derive(Clone, Copy, PartialEq)]
struct Waveform {
    /// The part of the clip's body the waveform stands in, and the part of that on show.
    area: Rect,
    shown: Rect,
    /// The time view the lane is laid out at, and the x of its start.
    view: TimeView,
    lane_left: f32,
    /// Where the clip is shown on the timeline.
    range: TimeRange,
    /// The width of a column, in points.
    step: f32,
    col: Color32,
    dynamic: bool,
    centered: bool,
    boost_quiet: bool,
}

/// Paints the waveform of `it`, shown over `range` of the timeline, in the picture of `face`, inside `visible`: the lower
/// part of the clip under the name band. One shape stands for every channel the clip plays, at the clip's Volume, in a lighter tone
/// of the clip's colour, one column a device pixel, drawn from the peaks of `sound` and at a close zoom from the
/// samples themselves, or from the clip's sound after its audio effects, as far as that goes. `preview`: a gesture shows
/// the clip changed. Quiet sources keep their recorded level unless View ▸ Boost Quiet Audio Waveforms is enabled.
pub(super) fn paint(
    app: &FilmcraftApp,
    cx: &ContentPainterCx<'_>,
    face: &ClipFace,
    visible: Rect,
    (it, range): (&TrackItem, TimeRange),
    sound: Sound<'_>,
    preview: bool,
) {
    let extras = &app.ui.extras;
    let body = face.picture;
    let area = Rect::from_min_max(pos2(body.min.x + 1.0, body.min.y), pos2(body.max.x - 1.0, body.max.y - 1.0));
    let shown = visible.intersect(area);
    if shown.width() <= 0.0 || shown.height() <= 0.0 || face.view.points_per_second <= 0.0 {
        return;
    }
    let ctx = cx.painter.ctx();
    let style = Waveform {
        area,
        shown,
        view: face.view,
        lane_left: face.lane_left,
        range,
        step: 1.0 / ctx.pixels_per_point().max(0.1),
        col: app.tl.peaks.ink(face.fill.0),
        dynamic: extras.dynamic_waveforms,
        centered: extras.centered_waveforms,
        boost_quiet: app.session.prefs.timeline.boost_quiet_waveforms,
    };
    let samples = style.samples(app, ctx, it, sound);
    // A live edit can change source timing or volume without changing the project's snapshot, and samples arrive while
    // nothing else changes.
    let shape = if preview || samples.is_some() {
        style.draw(it, sound, samples)
    } else {
        let mut meshes = app.tl.waveforms.borrow_mut();
        let key = (app.session.state.active_sequence, it.id);
        style.cached(&mut meshes, key, &app.session.project, sound, || style.draw(it, sound, None))
    };
    cx.clipped(shown, |cx| cx.data_shapes([shape]));
}

impl Waveform {
    fn cached(
        self,
        meshes: &mut Meshes,
        key: (Option<ItemId>, ClipId),
        project: &Arc<filmcraft_project::Project>,
        sound: Sound<'_>,
        draw: impl FnOnce() -> Shape,
    ) -> Shape {
        let project = Arc::downgrade(project);
        let peaks = Arc::downgrade(&sound.peaks.list);
        let effects = sound.effects.map(|e| (Arc::downgrade(&e.wave.peaks.list), e.wave.has_room()));
        if let Some(old) = meshes.get_mut(&key)
            && old.style == self
            && old.shaped == sound.shaped
            && old.project.ptr_eq(&project)
            && old.peaks.ptr_eq(&peaks)
            && match (&old.effects, &effects) {
                (Some(old), Some(now)) => old.0.ptr_eq(&now.0) && old.1 == now.1,
                (None, None) => true,
                _ => false,
            }
        {
            old.used = true;
            return old.shape.clone();
        }
        let shape = draw();
        meshes.insert(key, CachedMesh { project, peaks, effects, shaped: sound.shaped, style: self, shape: shape.clone(), used: true });
        shape
    }

    /// Seconds from the view's start to the clip's head: in f64, as the body's left edge can be too far off for an f32.
    fn head(self) -> f64 {
        (self.range.start - self.view.start).seconds()
    }

    /// Seconds of the timeline a column covers.
    fn width(self) -> f64 {
        f64::from(self.step) / self.view.points_per_second
    }

    /// The first and last column drawn: one past each side of what is on show, so the shape runs on under the clip
    /// rectangle instead of ending inside it.
    fn columns(self) -> (i64, i64) {
        let column_at = |x: f32| (f64::from(x - self.lane_left) / self.view.points_per_second - self.head()) / self.width();
        (column_at(self.shown.min.x).floor() as i64 - 1, column_at(self.shown.max.x).ceil() as i64 + 1)
    }

    /// The time in `it` where column `k` begins. While a gesture stretches the clip its item keeps its length, and the
    /// sound stretches with the body.
    fn time_at(self, it: &TrackItem, k: i64) -> Tick {
        let stretch = it.duration.seconds() / self.range.duration.seconds().max(1e-9);
        it.start + Tick::from_seconds_f64(k as f64 * self.width() * stretch)
    }

    /// The samples to draw `it` from, when the zoom is close enough to show them; those on show that are not here yet are
    /// read in the background.
    fn samples<'a>(self, app: &'a FilmcraftApp, ctx: &egui::Context, it: &TrackItem, sound: Sound<'a>) -> Option<Samples<'a>> {
        let (first, last) = self.columns();
        let cache = &app.tl.peaks.samples;
        let close = |from: f64, to: f64| (to - from).abs() < CLOSE;
        if let Some(e) = sound.effects {
            let at = |k: i64| e.wave.position(it, self.time_at(it, k));
            let (from, to) = (at(first), at(last + 1));
            return close(from, at(first + 1)).then(|| cache.request_clip(app, ctx, e, from.min(to)..=from.max(to))).flatten();
        }
        let at = |k: i64| it.source_time_at(self.time_at(it, k)).seconds();
        let (from, to) = (at(first), at(last + 1));
        let key = ((it.item, stream_of(&app.session.project, it)), sound.peaks.picked);
        close(from, at(first + 1)).then(|| cache.request(app, ctx, key, from.min(to)..=from.max(to))).flatten()
    }

    fn draw(self, it: &TrackItem, Sound { peaks, effects, shaped }: Sound<'_>, samples: Option<Samples<'_>>) -> Shape {
        let (first, last) = self.columns();
        let (head, width) = (self.head(), self.width());
        let media_at = |k: i64| it.source_time_at(self.time_at(it, k)).seconds();
        // where a column begins in the clip's sound after its effects, which counts from the clip's start
        let wave_at = |k: i64| effects.map(|e| e.wave.position(it, self.time_at(it, k)));
        // single samples make a line, which a hairline on a dense display would leave too faint
        let thin = if samples.is_some() { self.step.max(1.0) } else { self.step };
        // what is the same for every column is found once: the clip's Volume (one gain unless it has keyframes), and where
        // a column begins, which is where the one before it ended
        let volume = crate::panels::timeline_volume::waveform_gain(it);
        let level = shaped.then(|| filmcraft_render::audio_fx::plain_gain(it));
        let old = effects.filter(|e| !e.current).map(|e| filmcraft_render::audio_fx::plain_gain(&e.wave.clip));
        // the loudest of what is drawn, the clip's own gains aside: the effect wave's, with what the level effects have
        // changed since it was made, or the source's with all they do. Looked for at a few moments of the clip.
        let length = it.source_out() - it.source_in;
        let drawn = (0..=16).fold(0.0f32, |loudest, i| {
            let media = it.source_in + Tick(length.0 / 16 * i);
            let now = level.as_ref().map_or(1.0, |level| level(media));
            let had = old.as_ref().map_or(now, |old| old(media));
            loudest.max(match effects {
                Some(e) if had == now => e.wave.peaks.max,
                Some(e) if had > 0.01 => e.wave.peaks.max * (now / had),
                _ => peaks.max * now,
            })
        });
        // With Boost Quiet on, a level change made by an effect does not show while the boosted wave is at full height
        // before and after it; below full height it shows, up or down. Clip gain and Volume are multiplied in
        // afterwards: a cut always lowers the height, a raise does not show at full height.
        let gain = waveform_display_gain(peaks.max, drawn, it.gain_db, self.boost_quiet);
        let gain = if filmcraft_render::audio::muted(it) { 0.0 } else { gain };
        let remixed = filmcraft_render::remix::is_remixed(it);
        // the relation of the wave to its source at its head and at its end, found when a column needs it
        let mut relations = [None; 2];
        let mut from = (media_at(first), wave_at(first));
        let columns: Vec<[f32; 3]> = (first..=last)
            .map(|k| {
                let to = (media_at(k + 1), wave_at(k + 1));
                let read = |peaks: &Peaks, samples: Option<Samples<'_>>, from: f64, to: f64| {
                    samples.and_then(|samples| samples.span(from, to)).unwrap_or_else(|| peaks.span(from, to))
                };
                let media = it.source_time_at(self.time_at(it, k));
                let now = level.as_ref().map_or(1.0, |level| level(media));
                // what the older peaks hold of the level; one almost silent then has nothing left to bring back
                let had = old.as_ref().map_or(now, |old| old(media));
                let ((low, high), effect) = match (effects, from.1, to.1) {
                    (Some(e), Some(at), Some(until)) if had > 0.01 || had == now => {
                        let level = if had == now { 1.0 } else { now / had };
                        if e.wave.covers(at, until) {
                            (read(&e.wave.peaks, samples, at, until), level)
                        } else if let Some((past, at, until)) = e.wave.beside(at, until) {
                            (read(past, None, at, until), level)
                        } else if remixed {
                            // past its plan a remix plays nothing, and its media in order says nothing about it
                            ((0.0, 0.0), 1.0)
                        } else {
                            // further than any sound after the effects was read: the source, as much louder or
                            // quieter as the wave is nearest to here
                            let head = at.max(until) <= 0.0;
                            let near = *relations[usize::from(!head)].get_or_insert_with(|| relation(e.wave, peaks, head));
                            (read(peaks, None, from.0, to.0), now * near)
                        }
                    }
                    // the older wave was almost silent here: nothing of it can be brought back
                    (Some(_), ..) => (read(peaks, None, from.0, to.0), now),
                    _ => (read(peaks, samples, from.0, to.0), now),
                };
                from = to;
                let gain = volume(self.time_at(it, k)) * gain * effect;
                let on_scale = |level: f32| on_scale(level * gain, self.dynamic);
                let (top, bottom) = column(self.area, (on_scale(low), on_scale(high)), self.centered, thin);
                [self.lane_left + ((head + (k as f64 + 0.5) * width) * self.view.points_per_second) as f32, top, bottom]
            })
            .collect();
        Shape::from(strip(&columns, self.col))
    }
}

/// Seconds of a wave, from one of its ends, that [`relation`] goes by.
const NEARBY: f64 = 2.0;

/// How loud `wave` is against its source near its head, or its end, its Volume and Amplify effects aside: what stands
/// for the effects where none of the sound after them was read. The whole wave is gone by when the end is silent, so a
/// clip cut in a pause is not judged by the pause.
fn relation(wave: &Wave, source: &Peaks, head: bool) -> f32 {
    let made = &wave.clip;
    let speed = made.speed.abs().max(1e-6);
    let gain = filmcraft_render::audio_fx::plain_gain(made);
    let media = |i: usize| {
        let into = i as f64 / PEAKS_PER_SECOND * speed;
        if made.reverse { made.source_out().seconds() - into } else { made.source_in.seconds() + into }
    };
    let list = &wave.peaks.list;
    let over = |from: usize, to: usize| {
        let (mut after, mut before) = (0.0f32, 0.0f32);
        for (i, (low, high)) in list.iter().enumerate().take(to).skip(from) {
            let gain = gain(Tick::from_seconds_f64(media(i)));
            if gain > 0.01 {
                let (dry_low, dry_high) = source.span(media(i), media(i + 1));
                before += dry_low.abs().max(dry_high.abs()) * gain;
                after += low.abs().max(high.abs());
            }
        }
        (before > 0.5).then(|| (after / before).min(16.0))
    };
    let near = ((NEARBY * PEAKS_PER_SECOND) as usize).min(list.len());
    let (from, to) = if head { (0, near) } else { (list.len() - near, list.len()) };
    over(from, to).or_else(|| over(0, list.len())).unwrap_or(1.0)
}

/// [`span_over`] for a span of many peaks: the whole groups of [`COARSE`] peaks inside it are read from `coarse` (the
/// lowest and highest of each group of `list`), the peaks before and after them from `list`. The answer is the same;
/// zoomed far out, a column then reads a sixty-fourth of the peaks it stands for.
fn span_coarse(list: &[(f32, f32)], coarse: &[(f32, f32)], from: f64, to: f64) -> (f32, f32) {
    let (low, high) = (from.min(to), from.max(to));
    let len = list.len() as f64;
    if list.is_empty() || high <= 0.0 || low >= len || high - low < (2 * COARSE) as f64 {
        return span_over(list, from, to);
    }
    let (a, b) = (low.max(0.0) as usize, high.min(len).ceil() as usize);
    let (first, last) = (a.div_ceil(COARSE), b / COARSE);
    let over = |peaks: &[(f32, f32)], (l, h): (f32, f32)| peaks.iter().fold((l, h), |(l, h), (lo, hi)| (l.min(*lo), h.max(*hi)));
    let ends = over(list.get(last * COARSE..b).unwrap_or_default(), over(list.get(a..first * COARSE).unwrap_or_default(), (0.0, 0.0)));
    over(coarse.get(first..last).unwrap_or_default(), ends)
}

/// The lowest and highest level of `list` between the peaks `from` and `to` (either way round, as a reversed clip reads
/// its media). A span narrower than a peak takes the slope between the two peaks around it. Silence outside the list.
fn span_over(list: &[(f32, f32)], from: f64, to: f64) -> (f32, f32) {
    let (from, to) = (from.min(to), from.max(to));
    let len = list.len() as f64;
    if list.is_empty() || to <= 0.0 || from >= len {
        return (0.0, 0.0);
    }
    if to - from < 1.0 {
        // a peak's level sits at the middle of the span it was taken over
        let at = ((from + to) / 2.0 - 0.5).clamp(0.0, len - 1.0);
        let peak = |i: usize| list.get(i.min(list.len() - 1)).copied().unwrap_or_default();
        let (here, next, part) = (peak(at as usize), peak(at as usize + 1), at.fract() as f32);
        return (here.0 + (next.0 - here.0) * part, here.1 + (next.1 - here.1) * part);
    }
    let span = (from.max(0.0) as usize)..(to.min(len).ceil() as usize);
    list.get(span).unwrap_or_default().iter().fold((0.0, 0.0), |(l, h), (lo, hi)| (l.min(*lo), h.max(*hi)))
}

/// `level` (1 = full) as the waveform shows it: as it is, or with `dynamic` on a decibel scale, −48 dB to 0, on the side
/// of the middle it is on.
fn on_scale(level: f32, dynamic: bool) -> f32 {
    if !dynamic {
        return level;
    }
    let db = 20.0 * level.abs().max(1e-5).log10();
    ((db + 48.0) / 48.0).clamp(0.0, 1.0).copysign(level)
}

/// The top and bottom of a column whose sound goes from `low` to `high` (±1 = full) in `area`: about its middle when
/// `centered`, else standing on its bottom edge as high as the louder of the two. Never thinner than `hairline`, so
/// silence reads as a line.
fn column(area: Rect, (low, high): (f32, f32), centered: bool, hairline: f32) -> (f32, f32) {
    if centered {
        let y = |level: f32| area.center().y - level.clamp(-1.0, 1.0) * area.height() / 2.0;
        let (top, bottom) = (y(high), y(low));
        let short = (hairline - (bottom - top)).max(0.0) / 2.0;
        (top - short, bottom + short)
    } else {
        let h = (low.abs().max(high.abs()).min(1.0) * area.height()).max(hairline);
        (area.max.y - h, area.max.y)
    }
}

/// A filled band through `columns` (x, top, bottom).
fn strip(columns: &[[f32; 3]], color: Color32) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    mesh.reserve_vertices(2 * columns.len());
    mesh.reserve_triangles(2 * columns.len().saturating_sub(1));
    for (i, &[x, top, bottom]) in columns.iter().enumerate() {
        mesh.colored_vertex(pos2(x, top), color);
        mesh.colored_vertex(pos2(x, bottom), color);
        if i > 0 {
            let v = 2 * i as u32;
            mesh.add_triangle(v - 2, v - 1, v);
            mesh.add_triangle(v - 1, v, v + 1);
        }
    }
    mesh
}

/// The colour of a waveform on a clip of colour `fill`: a lighter tone of the clip, only as light as it needs to stand
/// out, or a darker one on a label colour too bright for that.
fn ink(fill: Color32) -> Color32 {
    use craft::theme::{Rgba, contrast_ratio};
    const LIGHTER: f64 = 3.0;
    const DARKER: f64 = 4.5;
    let ratio = |a: Color32, b: Color32| contrast_ratio(Rgba(a.to_array()), Rgba(b.to_array()));
    let toned = |to: Color32, want: f64| (1..=20).map(|i| fill.lerp_to_gamma(to, i as f32 / 20.0)).find(|c| ratio(*c, fill) >= want);
    // towards the clip's own hue at its brightest, so the tone keeps its colour; white where that is not light enough
    let most = fill.r().max(fill.g()).max(fill.b()).max(1);
    let full = |v: u8| (u32::from(v) * 255 / u32::from(most)) as u8;
    let vivid = Color32::from_rgb(full(fill.r()), full(fill.g()), full(fill.b())).lerp_to_gamma(Color32::WHITE, 0.3);
    toned(vivid, LIGHTER).or_else(|| toned(Color32::WHITE, LIGHTER)).or_else(|| toned(Color32::BLACK, DARKER)).unwrap_or(Color32::BLACK)
}

/// The gain a clip's waveform is drawn with: the clip's own, so its height is the level that is heard, 0 dB full, and a
/// quiet recording looks quiet. With `boost_quiet` (View ▸ Boost Quiet Audio Waveforms) the source is also brought
/// towards full scale, by at most +12 dB, so a near-silent track (room tone at −50 dBFS) does not look like a loud one.
/// The boost alone never takes `drawn_peak`, the loudest of what is drawn (after the effects), past full scale: so while
/// the boosted wave is at full height, a level change made by the effects that leaves it there, up or down, does not show.
fn waveform_display_gain(source_peak: f32, drawn_peak: f32, clip_gain_db: f64, boost_quiet: bool) -> f32 {
    const MAX_BOOST: f32 = 3.981_072; // +12 dB
    let full = |peak: f32| 1.0 / peak.max(1e-9);
    let boost = if boost_quiet { full(source_peak).clamp(1.0, MAX_BOOST).min(full(drawn_peak).max(1.0)) } else { 1.0 };
    filmcraft_render::audio::db_to_gain(clip_gain_db) * boost
}

/// A key that changes when the sound of sequence `item` does: its audio segments (clips,
/// transitions, mixer state; see `filmcraft_render::preview::audio_segments`) and its length.
fn sequence_audio_key(project: &filmcraft_project::Project, item: ItemId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for seg in filmcraft_render::preview::audio_segments(project, item) {
        (seg.first_sample, seg.samples, seg.hash).hash(&mut h);
    }
    project.sequence(item).map(|q| (q.duration().0, q.settings.sample_rate)).hash(&mut h);
    // which cameras of a multi-camera source are heard is no part of its segments
    if let Some(cameras) = project.sequence(item).and_then(|q| q.multicam.as_ref()) {
        (cameras.audio as u8).hash(&mut h);
        cameras.cameras.iter().for_each(|c| (c.video_track.map(|t| t.0), c.audio_tracks.iter().map(|t| t.0).collect::<Vec<_>>()).hash(&mut h));
    }
    h.finish()
}

/// Most peaks one waveform keeps (16 Mi pairs, 128 MiB: over 24 hours of audio), and how many it
/// reserves up front. The length comes from the project or the file's header, so it must not
/// size an allocation.
const MAX_PEAKS: usize = 1 << 24;
const INITIAL_PEAKS: usize = 1 << 16;

/// The lowest and highest sample of each channel over one peak's span.
#[derive(Default)]
struct Spans(Vec<(f32, f32)>);

impl Spans {
    /// Takes `samples` of channel `channel` into its span.
    fn take(&mut self, channel: usize, samples: &[f32]) {
        if self.0.len() <= channel {
            self.0.resize(channel + 1, (0.0, 0.0));
        }
        if let Some(span) = self.0.get_mut(channel) {
            *span = samples.iter().fold(*span, |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        }
    }

    /// The channels' spans averaged into one peak, and the spans started again. The spans are averaged and not the
    /// samples, so channels in opposite phase do not cancel out.
    fn finish(&mut self) -> (f32, f32) {
        let n = self.0.len().max(1) as f32;
        let (lo, hi) = self.0.iter().fold((0.0, 0.0), |(l, h), (lo, hi)| (l + lo, h + hi));
        self.0.fill((0.0, 0.0));
        (lo / n, hi / n)
    }
}

/// Min/max peaks of `samples` samples at `sr`, averaged over the channels, `read(start, n)` giving `n` samples of each
/// channel from `start`, on the grid media peaks use: one per 256 samples at 48 kHz, whatever the rate. Peak `k` holds the
/// samples from `k·256·sr/48000` to the next peak's, so a painter that reads 256/48000 s a peak finds a sound where it is
/// at 44.1 kHz too, not later and later.
/// `None` when a read fails.
pub(super) fn grid_peaks(sr: u32, samples: i64, read: impl FnMut(i64, usize) -> Option<Vec<Vec<f32>>>) -> Option<Vec<(f32, f32)>> {
    let mut grid = Grid::default();
    grid.fill(sr, samples, read).then_some(grid.peaks)
}

/// The peaks of [`grid_peaks`] as far as they are made, so a read that was put off can be gone on from.
#[derive(Default)]
pub(super) struct Grid {
    pub(super) peaks: Vec<(f32, f32)>,
    /// The samples taken since the last peak, the sample the next one ends before, and the first sample not read yet.
    spans: Spans,
    next: u64,
    at: u64,
}

impl Grid {
    /// Reads on up to `samples` samples, as [`grid_peaks`] does. `false` when a read fails: what was made before it is
    /// kept, and the next call starts with that read.
    pub(super) fn fill(&mut self, sr: u32, samples: i64, mut read: impl FnMut(i64, usize) -> Option<Vec<Vec<f32>>>) -> bool {
        let sr = u64::from(sr.max(1));
        let edge = |k: u64| k.saturating_mul(256).saturating_mul(sr) / 48_000;
        let total = u64::try_from(samples).unwrap_or(0).min(edge(MAX_PEAKS as u64));
        let chunk = edge(750).max(1);
        if self.at == 0 {
            self.peaks.reserve(usize::try_from(total / edge(1).max(1) + 1).unwrap_or(0).min(INITIAL_PEAKS));
            self.next = edge(1).max(1);
        }
        while self.at < total {
            let n = chunk.min(total - self.at);
            let (Ok(start), Ok(frames)) = (i64::try_from(self.at), usize::try_from(n)) else { return false };
            let Some(block) = read(start, frames) else { return false };
            let end = self.at + n;
            let mut done = 0usize;
            while self.at < end {
                if self.at >= self.next {
                    self.peaks.push(self.spans.finish());
                    self.next = edge(self.peaks.len() as u64 + 1).max(self.next + 1);
                }
                let run = (self.next.min(end) - self.at) as usize;
                for (c, samples) in block.iter().enumerate() {
                    // a short read is silence where it falls short
                    self.spans.take(c, samples.get(done..(done + run).min(samples.len())).unwrap_or_default());
                }
                done += run;
                self.at += run as u64;
            }
        }
        // the last peak, once: `next` is 0 after it
        if total > 0 && self.next > 0 {
            self.peaks.push(self.spans.finish());
            self.next = 0;
        }
        true
    }
}

/// How a source-peak scan ended.
pub(super) enum ScanResult {
    Made(Vec<(f32, f32)>),
    /// A read deferred because media data is still loading (`pending`): retry once it
    /// has arrived; do not settle the key. Carries the peaks made so far and the next
    /// unread sample so the retry resumes there instead of restarting at sample zero.
    Retry {
        peaks: Vec<(f32, f32)>,
        next: usize,
    },
    /// A read failed permanently: settle the key; do not cache the incomplete prefix.
    Failed,
}

/// [`source_peaks_outcome_from`] starting at sample zero.
#[cfg(test)]
pub(super) fn source_peaks_outcome(src: &dyn filmcraft_media::MediaSource, stream: usize, dur: Tick) -> ScanResult {
    source_peaks_outcome_from(src, stream, dur, None)
}

/// Whether a sound `dur` long is read to its end within `limit` peaks.
fn read_whole(dur: Tick, limit: usize) -> bool {
    dur.to_units_floor(48_000) <= limit.saturating_mul(256) as i64
}

/// [`first_peaks`] of every channel, at most [`MAX_PEAKS`].
#[cfg(test)]
pub(super) fn source_peaks_outcome_from(
    src: &dyn filmcraft_media::MediaSource,
    stream: usize,
    dur: Tick,
    resume: Option<(usize, Vec<(f32, f32)>)>,
) -> ScanResult {
    first_peaks(src, stream, None, dur, MAX_PEAKS, resume, &|_| true)
}

/// Min/max peaks (one per 256 samples at 48 kHz) of audio stream `stream` of `src`, `dur` long, averaged
/// over its channels (or over those `picked` alone), optionally resuming a deferred scan at `resume` (next unread sample
/// and the peaks made for the samples before it). At most `limit` peaks: a longer sound is not read to its end
/// ([`read_whole`]). `made` is given all the peaks made so far after each step, and says whether to read on. The peaks
/// made so far are an incomplete prefix either way: `Retry` when a read deferred because data is still loading or `made`
/// stopped it, `Failed` when it failed for any other reason. Any `filmcraft_media::pending` mark left by an earlier scan on this (reused) worker
/// thread is consumed first, so only this scan's own reads can turn its failure into a retry;
/// a mark this scan sets is left for the caller to consume.
fn first_peaks(
    src: &dyn filmcraft_media::MediaSource,
    stream: usize,
    picked: Option<Picked>,
    dur: Tick,
    limit: usize,
    resume: Option<(usize, Vec<(f32, f32)>)>,
    made: &dyn Fn(&[(f32, f32)]) -> bool,
) -> ScanResult {
    let _ = filmcraft_media::pending::take();
    let sr = 48_000u32;
    // clamp in i64 before narrowing, and saturate so the limit itself fits a 32-bit usize
    let total = dur.to_units_floor(sr as i64).max(0).min(limit.saturating_mul(256) as i64) as usize;
    let (mut s, mut out) = match resume {
        Some((next, peaks)) if next <= total => (next, peaks),
        _ => (0, Vec::with_capacity((total / 256 + 1).min(INITIAL_PEAKS))),
    };
    let chunk = 48_000 * 4;
    while s < total {
        let n = chunk.min(total - s);
        match src.audio_stream(stream, s as i64, n, sr) {
            Ok(buf) => {
                let mut spans = Spans::default();
                let frames = buf.channels.iter().map(Vec::len).max().unwrap_or(0);
                let played: Vec<&[f32]> = match picked {
                    Some(picked) => picked.of_buffer(&buf.channels),
                    None => buf.channels.iter().map(Vec::as_slice).collect(),
                };
                for at in (0..frames).step_by(256) {
                    for (c, samples) in played.iter().enumerate() {
                        spans.take(c, samples.get(at..(at + 256).min(samples.len())).unwrap_or_default());
                    }
                    out.push(spans.finish());
                }
            }
            Err(_) => {
                return if filmcraft_media::pending::is_set() { ScanResult::Retry { peaks: out, next: s } } else { ScanResult::Failed };
            }
        }
        s += n;
        if !made(&out) && s < total {
            return ScanResult::Retry { peaks: out, next: s };
        }
    }
    ScanResult::Made(out)
}

/// The peaks of a file's sound: those the media cache holds for `request` (unless `reuse` is off), else those `read`
/// makes, which are put in the cache when it read the sound without a failure, `whole` (not cut off at the most peaks a
/// waveform keeps), and the file did not change meanwhile.
fn cached_peaks(
    request: Option<&peak_cache::Request>,
    reuse: bool,
    services: &dyn filmcraft_engine::Services,
    whole: bool,
    read: impl FnOnce() -> ScanResult,
) -> ScanResult {
    let key = request.and_then(|request| request.key(services));
    if reuse
        && let (Some(request), Some(key)) = (request, &key)
        && let Some(list) = peak_cache::load(&request.cache, key)
    {
        return ScanResult::Made(list);
    }
    let result = read();
    if whole
        && let ScanResult::Made(list) = &result
        && let (Some(request), Some(key)) = (request, key)
        && request.key(services).as_ref() == Some(&key)
        && let Err(e) = peak_cache::store(&request.cache, &key, list)
    {
        log::warn!("waveform cache: {}: {e}", request.cache.display());
    }
    result
}

/// Waveform peaks of audio stream `stream` of `item` (a clip's `audio_stream`), submitting the job that makes them when
/// none shows or runs, for a panel other than the Timeline (the monitors' waveforms). It pumps the peak queue first, as
/// the Timeline does before it draws: with the Timeline hidden nothing else builds the queue or takes its results.
///
/// The clip is what the user looks at now: it does not wait for the Timeline's sounds, and until its waveform is made this
/// is the part of it that is, from the start on, with another pass soon for more.
pub(crate) fn request_peaks(app: &mut FilmcraftApp, ctx: &egui::Context, item: ItemId, stream: usize) -> Option<Arc<Vec<(f32, f32)>>> {
    pump_peaks(app, ctx);
    let peaks = &app.tl.peaks;
    if app.session.project.sequence(item).is_some() {
        return peaks.request(app, Some(ctx), item, stream);
    }
    let key = ((item, stream), None);
    if let Some(peaks) = peaks.media_peaks(app, Some(ctx), key, true) {
        return Some(peaks.list.clone());
    }
    if [&peaks.lane, &peaks.asked].into_iter().any(|lane| lane.existing().is_some_and(|queue| queue.contains(&key))) {
        ctx.request_repaint_after(LOOK);
    }
    peaks.so_far(app, key)
}

/// A linked composition that fails and reads again, for the tests of the waveforms.
#[cfg(test)]
pub(super) mod flaky_link {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use filmcraft_media::{FrameRequest, MediaError, MediaInfo, MediaSource};
    use filmcraft_project::{ClipId, ItemKind, MediaRef};

    use super::{FilmcraftApp, ItemId};

    pub(crate) struct Link {
        info: MediaInfo,
        pub(crate) fail: AtomicBool,
        /// How many reads of the sound failed.
        pub(crate) refused: AtomicUsize,
    }

    impl MediaSource for Link {
        fn info(&self) -> &MediaInfo {
            &self.info
        }
        fn video_frame(&self, _: FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            if self.fail.load(Ordering::Relaxed) {
                return Err(MediaError::Decode("gone".into()));
            }
            Ok(Arc::new(filmcraft_frame::VideoFrame::rgba8(2, 2, vec![0; 16])))
        }
        fn audio(&self, _: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            if self.fail.load(Ordering::Relaxed) {
                self.refused.fetch_add(1, Ordering::Relaxed);
                return Err(MediaError::Decode("gone".into()));
            }
            Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![vec![0.5; frames]; 2] })
        }
        fn audio_stream(&self, _: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.audio(start, frames, sample_rate)
        }
    }

    /// The demo project with the media of its first audio clip made a linked composition read by a [`Link`].
    pub(crate) fn demo(ctx: &egui::Context) -> (FilmcraftApp, ItemId, ClipId, Arc<Link>) {
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(ctx);
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let mut app = FilmcraftApp::new(session, ctx);
        let clip = app.session.active_sequence().unwrap().audio_tracks.iter().flat_map(|t| &t.items).next().unwrap().clone();
        let item = app.session.project.resolve_media(clip.item).unwrap().0;
        let info = app.session.source(item).unwrap().info().clone();
        if let Some(ItemKind::Media(m)) = Arc::make_mut(&mut app.session.project).items.get_mut(&item).map(|i| &mut i.kind) {
            m.media = MediaRef::File { path: "/nowhere/intro.craftlink".into() };
        }
        let link = Arc::new(Link { info, fail: AtomicBool::new(false), refused: AtomicUsize::new(0) });
        app.session.media.insert(item, link.clone());
        (app, item, clip.id, link)
    }

    /// A monitor's frame that fails and then reads: one recovery of `item`.
    pub(crate) fn recover(app: &FilmcraftApp, item: ItemId, link: &Arc<Link>) {
        let monitor = app.session.media.monitor_source(&app.session.project, item, link.clone());
        let request = FrameRequest { time: filmcraft_time::Tick(0), scale: 1.0 };
        let before = app.session.media.recoveries_of(item);
        let failing = link.fail.swap(true, Ordering::Relaxed);
        let _ = monitor.video_frame(request);
        link.fail.store(false, Ordering::Relaxed);
        let _ = monitor.video_frame(request);
        link.fail.store(failing, Ordering::Relaxed);
        assert!(app.session.media.recoveries_of(item) > before, "a recovery");
    }
}

#[cfg(test)]
#[path = "waveforms_open_tests.rs"]
mod open_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;
    use filmcraft_media::Generator;
    use filmcraft_media::generators::GeneratorSource;
    use filmcraft_time::{FrameRate, TICKS_PER_SECOND};

    /// The sound of a clip whose effects do not change it.
    fn sound(peaks: &Peaks) -> Sound<'_> {
        Sound { peaks, effects: None, shaped: false }
    }

    #[test]
    fn waveform_mesh_reuses_only_matching_snapshots_peaks_and_display_settings() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let mut clip = session.active_sequence().unwrap().audio_tracks[0].items[0].clone();
        clip.start = Tick::ZERO;
        let clip = &clip;
        let key = (session.state.active_sequence, clip.id);
        let mut meshes = Meshes::default();
        let body = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 48.0));
        let style = Waveform {
            area: body,
            shown: body.shrink(1.0),
            view: TimeView { start: Tick::ZERO, points_per_second: 40.0 },
            lane_left: body.min.x,
            range: clip.range(),
            step: 1.0,
            col: Color32::WHITE,
            dynamic: false,
            centered: true,
            boost_quiet: false,
        };
        let source = || Peaks::new(vec![(-0.1, 0.2); 6000]);
        let peaks = source();
        let project = &session.project;
        let first = style.cached(&mut meshes, key, project, sound(&peaks), || style.draw(clip, sound(&peaks), None));
        assert!(matches!(&first, Shape::Mesh(mesh) if !mesh.vertices.is_empty()));
        meshes.get_mut(&key).unwrap().used = false;
        let again = style.cached(&mut meshes, key, project, sound(&peaks), || panic!("unchanged waveform rebuilt"));
        assert_eq!(first, again);
        assert!(meshes[&key].used);
        for changed in [
            Waveform { shown: body.shrink(5.0), ..style },
            Waveform { area: body.expand(3.0), ..style },
            Waveform { view: TimeView { start: Tick(TICKS_PER_SECOND / 100), ..style.view }, ..style },
            Waveform { step: 0.5, ..style },
            Waveform { dynamic: true, ..style },
            Waveform { centered: false, ..style },
            Waveform { boost_quiet: true, ..style },
            Waveform { col: Color32::BLACK, ..style },
        ] {
            let fresh = changed.draw(clip, sound(&peaks), None);
            assert_ne!(first, fresh);
            assert_eq!(changed.cached(&mut meshes, key, project, sound(&peaks), || changed.draw(clip, sound(&peaks), None)), fresh);
            assert_eq!(style.cached(&mut meshes, key, project, sound(&peaks), || style.draw(clip, sound(&peaks), None)), first);
        }
        let regenerated = source();
        assert_eq!(style.cached(&mut meshes, key, project, sound(&regenerated), || Shape::Noop), Shape::Noop);
        let reopened = Arc::new(filmcraft_project::Project::default());
        assert_eq!(style.cached(&mut meshes, key, &reopened, sound(&regenerated), || first.clone()), first);
        assert_eq!(meshes.len(), 1);
    }

    /// Before a clip's wave after its effects is made, View ▸ Show Effects in Audio Waveforms decides whether their
    /// level is put on the source's: the shape drawn with it on is not kept when it is turned off.
    #[test]
    fn a_waveform_is_drawn_again_when_effects_are_no_longer_shown() {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let mut clip = session.active_sequence().unwrap().audio_tracks[0].items[0].clone();
        clip.start = Tick::ZERO;
        let mut amplify = filmcraft_project::find_effect("amplify").unwrap().instance();
        amplify.param_mut("gain").unwrap().value = filmcraft_project::ParamValue::Float(-20.0);
        clip.effects.push(amplify);
        let body = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 48.0));
        let style = Waveform {
            area: body,
            shown: body.shrink(1.0),
            view: TimeView { start: Tick::ZERO, points_per_second: 40.0 },
            lane_left: body.min.x,
            range: clip.range(),
            step: 1.0,
            col: Color32::WHITE,
            dynamic: false,
            centered: true,
            boost_quiet: false,
        };
        let peaks = Peaks::new(vec![(-0.5, 0.5); 6000]);
        let mut meshes = Meshes::default();
        let key = (session.state.active_sequence, clip.id);
        let shaped = Sound { shaped: true, ..sound(&peaks) };
        let with = style.cached(&mut meshes, key, &session.project, shaped, || style.draw(&clip, shaped, None));
        let without = style.cached(&mut meshes, key, &session.project, sound(&peaks), || style.draw(&clip, sound(&peaks), None));
        assert_ne!(with, without);
    }

    #[test]
    fn quiet_waveform_height_uses_source_level_unless_boosted() {
        let quiet = 10.0_f32.powf(-18.0 / 20.0);
        let height = |source_peak: f32, column_peak: f32, clip_gain_db: f64, dynamic: bool, boost_quiet: bool| {
            on_scale(column_peak * waveform_display_gain(source_peak, source_peak, clip_gain_db, boost_quiet), dynamic)
        };
        let near = |actual: f32, expected: f32| assert!((actual - expected).abs() < 1e-5, "got {actual}, expected {expected}");

        near(height(quiet, quiet, 0.0, false, false), quiet);
        near(height(1.0, 1.0, 0.0, false, false), 1.0);
        near(height(quiet, quiet, 0.0, true, false), 30.0 / 48.0);
        near(height(1.0, 1.0, 0.0, true, false), 1.0);
        near(height(quiet, quiet, 0.0, false, true), 10.0_f32.powf(-6.0 / 20.0));
        near(height(quiet, quiet, 0.0, true, true), 42.0 / 48.0);
        near(height(1.0, 1.0, 0.0, true, true), 1.0);

        near(height(quiet, quiet, -6.0, true, false), 24.0 / 48.0);
        near(height(quiet, quiet, -6.0, true, true), 36.0 / 48.0);
        near(height(quiet, quiet * 0.5, 0.0, false, false), quiet * 0.5);
        near(height(0.0, 0.0, 0.0, true, true), 0.0);
        near(height(0.0, 0.0, 0.0, false, true), 0.0);

        // A sub-full-scale column exposes attenuation that a saturated column would hide.
        let half_db = 20.0 * 0.5_f32.log10();
        let attenuated_half = 0.5 * 10.0_f32.powf(-6.0 / 20.0);
        for (dynamic, half, attenuated) in [(false, 0.5, attenuated_half), (true, (48.0 + half_db) / 48.0, (42.0 + half_db) / 48.0)] {
            for source_peak in [1.0, 2.0] {
                near(height(source_peak, 0.5, 0.0, dynamic, false), half);
                near(height(source_peak, 0.5, 0.0, dynamic, true), half);
                near(height(source_peak, 0.5, -6.0, dynamic, false), attenuated);
                near(height(source_peak, 0.5, -6.0, dynamic, true), attenuated);
            }
        }
    }

    #[test]
    fn a_source_claiming_an_absurd_duration_does_not_size_the_peak_buffer() {
        // a color matte has no audio, so the read stops at once; the duration is what must not allocate
        let src = GeneratorSource::new(Generator::ColorMatte { color: [0.0; 4] }, 16, 16, FrameRate::FPS_24, Tick(i64::MAX / 8));
        let len = match source_peaks_outcome(&src, 0, Tick(i64::MAX / 8)) {
            ScanResult::Made(list) => list.len(),
            _ => 0,
        };
        assert!(len <= MAX_PEAKS);
    }

    /// A source whose audio streams are different constants (0.1 for stream 0, 0.5 for stream 1).
    struct TwoStreams(filmcraft_media::MediaInfo);

    impl filmcraft_media::MediaSource for TwoStreams {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.0
        }
        fn video_frame(&self, _req: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::NoStream("video"))
        }
        fn audio(&self, _start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![vec![0.1; frames]] })
        }
        fn audio_stream(&self, stream: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            match stream {
                0 => self.audio(start, frames, sample_rate),
                1 => Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![vec![0.5; frames]] }),
                _ => Err(filmcraft_media::MediaError::NoStream("audio")),
            }
        }
    }

    fn one_second(name: &str) -> filmcraft_media::MediaInfo {
        filmcraft_media::MediaInfo {
            name: name.into(),
            kind: filmcraft_media::MediaKind::Movie,
            duration: Tick(TICKS_PER_SECOND),
            video: None,
            audio_streams: Vec::new(),
            container: "mkv".into(),
            start_timecode: None,
            drop_frame_timecode: false,
            file_size: None,
        }
    }

    #[test]
    fn each_audio_stream_gets_its_own_waveform_peaks() {
        let src = TwoStreams(one_second("two.mkv"));
        let first = match source_peaks_outcome(&src, 0, Tick(TICKS_PER_SECOND)) {
            ScanResult::Made(list) => list,
            _ => panic!("stream 0 reads"),
        };
        let second = match source_peaks_outcome(&src, 1, Tick(TICKS_PER_SECOND)) {
            ScanResult::Made(list) => list,
            _ => panic!("stream 1 reads"),
        };
        assert!(!first.is_empty() && first.len() == second.len());
        let ScanResult::Made(cut) = first_peaks(&src, 0, None, Tick(TICKS_PER_SECOND), 4, None, &|_| true) else { panic!("stream 0 reads") };
        assert_eq!(cut, first[..4], "at most as many peaks as asked for");
        assert!(read_whole(Tick(TICKS_PER_SECOND), MAX_PEAKS) && !read_whole(Tick(TICKS_PER_SECOND), 4), "a sound over the limit is not read whole");
        assert!(first.iter().all(|&(_, hi)| (hi - 0.1).abs() < 1e-6), "stream 0 is the quiet one");
        assert!(second.iter().all(|&(_, hi)| (hi - 0.5).abs() < 1e-6), "stream 1 is its own audio, not stream 0 again");
        assert!(matches!(source_peaks_outcome(&src, 2, Tick(TICKS_PER_SECOND)), ScanResult::Failed), "a missing stream has no peaks");
    }

    /// A stereo source whose left channel alone carries a sound, or whose channels cancel each other when summed.
    struct Stereo(TwoStreams, [f32; 2]);

    impl filmcraft_media::MediaSource for Stereo {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            self.0.info()
        }
        fn video_frame(&self, req: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            self.0.video_frame(req)
        }
        fn audio(&self, _start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: self.1.iter().map(|v| vec![*v; frames]).collect() })
        }
        fn audio_stream(&self, _stream: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.audio(start, frames, sample_rate)
        }
    }

    /// A clip that plays a channel the buffer does not have (channel 3 of a file whose proxy has two) is heard on
    /// channel 0, and its waveform and samples show that channel.
    #[test]
    fn a_picked_channel_the_buffer_does_not_have_is_its_first() {
        let src = Stereo(TwoStreams(one_second("proxy")), [0.25, 0.75]);
        let picked = |c: u16| Some(Picked([c, u16::MAX, u16::MAX, u16::MAX, u16::MAX, u16::MAX]));
        let peaks = |picked| match first_peaks(&src, 0, picked, Tick(TICKS_PER_SECOND), MAX_PEAKS, None, &|_| true) {
            ScanResult::Made(list) => list,
            _ => panic!("the scan reads"),
        };
        assert_eq!(peaks(picked(2)), peaks(picked(0)));
        assert_ne!(peaks(picked(2)), peaks(picked(1)));
        let buffer = vec![vec![0.25], vec![0.75]];
        assert_eq!(picked(2).unwrap().of_buffer(&buffer), [&buffer[0][..]]);
    }

    /// Finishes the peak jobs that were sent.
    fn finish_peaks(app: &mut FilmcraftApp, ctx: &egui::Context) {
        while !app.tl.peaks.lane.idle() {
            pump_peaks(app, ctx);
            std::thread::yield_now();
        }
    }

    /// The sound of a linked composition is read again after a recovery only where it had failed, for the item's own
    /// peaks and for those of a sequence that plays it.
    #[test]
    fn a_recovery_reads_a_failed_sound_again_and_no_finished_one() {
        for nest in [false, true] {
            let ctx = egui::Context::default();
            let (mut app, item, _, link) = flaky_link::demo(&ctx);
            let of = if nest { app.session.state.active_sequence.unwrap() } else { item };
            pump_peaks(&mut app, &ctx);
            let shown = |app: &FilmcraftApp| app.tl.peaks.request(app, Some(&ctx), of, 0).is_some();
            link.fail.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(!shown(&app));
            finish_peaks(&mut app, &ctx);
            assert!(!shown(&app), "a failed read is not drawn as silence");
            assert!(app.tl.peaks.lane.idle(), "nor tried again every pass");
            link.fail.store(false, std::sync::atomic::Ordering::Relaxed);
            flaky_link::recover(&app, item, &link);
            assert!(!shown(&app));
            assert!(!app.tl.peaks.lane.idle(), "tried again after the recovery");
            finish_peaks(&mut app, &ctx);
            assert!(shown(&app), "nest {nest}");
            flaky_link::recover(&app, item, &link);
            assert!(shown(&app));
            assert!(app.tl.peaks.lane.idle(), "nest {nest}: finished peaks are not read again");
        }
    }

    /// Lets the Timeline's clock run on to `time`.
    fn pass_at(app: &mut FilmcraftApp, ctx: &egui::Context, time: f64) {
        let mut out = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |_| {});
        out.textures_delta.clear();
        pump_peaks(app, ctx);
    }

    /// A linked sound that fails while no picture does is read again after a while, and at once when its source is
    /// read anew, for the item and for a nest that plays it, peaks and samples.
    #[test]
    fn a_failed_linked_sound_is_tried_again_without_a_failed_picture() {
        for (nest, read_anew) in [(false, false), (true, false), (true, true)] {
            let ctx = egui::Context::default();
            let (mut app, item, _, link) = flaky_link::demo(&ctx);
            let of = if nest { app.session.state.active_sequence.unwrap() } else { item };
            pass_at(&mut app, &ctx, 1.0);
            let shown = |app: &FilmcraftApp| app.tl.peaks.request(app, Some(&ctx), of, 0).is_some();
            link.fail.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(!shown(&app));
            finish_peaks(&mut app, &ctx);
            assert!(!shown(&app));
            pass_at(&mut app, &ctx, 1.1);
            assert!(!shown(&app) && app.tl.peaks.lane.idle(), "not tried every pass");
            link.fail.store(false, std::sync::atomic::Ordering::Relaxed);
            if read_anew {
                // as Refresh Linked Compositions does
                app.session.media.insert(item, link.clone());
                pass_at(&mut app, &ctx, 1.2);
            } else {
                pass_at(&mut app, &ctx, 60.0);
            }
            assert!(!shown(&app));
            finish_peaks(&mut app, &ctx);
            assert!(shown(&app), "nest {nest}, read anew {read_anew}");
        }
    }

    /// The wait grown over a long failure is not the wait for the next one.
    #[test]
    fn a_failure_long_after_a_healed_link_is_tried_again_soon() {
        let ctx = egui::Context::default();
        let mut retry = super::LinkRetry::default();
        let pump = |retry: &mut super::LinkRetry, time: f64| {
            let mut out = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |_| {});
            out.textures_delta.clear();
            retry.pump(&ctx, 0);
        };
        let mut time = 1.0;
        // failing for long: each retry asks for the next
        for _ in 0..12 {
            retry.want();
            pump(&mut retry, time);
            time += 301.0;
            pump(&mut retry, time);
        }
        // healed, and one short failure an hour later
        time += 3600.0;
        let before = retry.tick();
        retry.want();
        pump(&mut retry, time);
        pump(&mut retry, time + 3.0);
        assert!(retry.tick() > before, "tried again after seconds");
    }

    /// A link that goes on failing costs one read a job, and from the second try on the rest of the nest's sound shows.
    #[test]
    fn a_nest_with_a_failing_linked_sound_shows_its_other_sounds() {
        let ctx = egui::Context::default();
        let (mut app, _, _, link) = flaky_link::demo(&ctx);
        let nest = app.session.state.active_sequence.unwrap();
        let loudest = |app: &FilmcraftApp| app.tl.peaks.request(app, Some(&ctx), nest, 0).map(|p| p.iter().fold(0.0f32, |a, (_, high)| a.max(*high)));
        pass_at(&mut app, &ctx, 1.0);
        link.fail.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(loudest(&app).is_none());
        finish_peaks(&mut app, &ctx);
        assert!(loudest(&app).is_none(), "one failure may be over by the next read");
        assert_eq!(link.refused.load(std::sync::atomic::Ordering::Relaxed), 1, "not asked again in the same job");
        pass_at(&mut app, &ctx, 1.1);
        pass_at(&mut app, &ctx, 60.0);
        assert!(loudest(&app).is_none());
        finish_peaks(&mut app, &ctx);
        let high = loudest(&app);
        assert!(high.is_some_and(|high| high > 0.0), "{high:?}");
        assert_eq!(link.refused.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    /// The blocks of a nest's samples read while a linked sound failed are not kept as silence.
    #[test]
    fn samples_of_a_failed_linked_sound_are_read_again() {
        let ctx = egui::Context::default();
        let (mut app, _, _, link) = flaky_link::demo(&ctx);
        let nest = app.session.state.active_sequence.unwrap();
        let loud = |app: &mut FilmcraftApp, time: f64| {
            for _ in 0..3 {
                pass_at(app, &ctx, time);
                let signal = app.tl.peaks.retry_signal(app);
                app.tl.peaks.samples.pump(&ctx, signal);
                let span = app.tl.peaks.samples.request(app, &ctx, ((nest, 0), None), 0.0..=0.5).unwrap().span(0.1, 0.2);
                while !app.tl.peaks.samples.idle() {
                    app.tl.peaks.samples.pump(&ctx, signal);
                    std::thread::yield_now();
                }
                if span.is_some() {
                    return span;
                }
            }
            None
        };
        link.fail.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(loud(&mut app, 1.0), None, "no samples, not silent ones");
        link.fail.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(loud(&mut app, 60.0).is_some_and(|(_, high)| high > 0.0));
    }

    /// One waveform stands for every channel: a sound on the right alone shows, and channels in opposite phase do not
    /// cancel to a flat line.
    #[test]
    fn a_waveform_averages_the_peaks_of_every_channel() {
        for (channels, level) in [([0.0, 0.8], 0.4), ([0.6, -0.6], 0.3), ([0.5, 0.5], 0.5)] {
            let src = Stereo(TwoStreams(one_second("stereo.wav")), channels);
            let ScanResult::Made(peaks) = source_peaks_outcome(&src, 0, Tick(TICKS_PER_SECOND)) else { panic!("the stereo source reads") };
            let got = peaks.iter().fold(0f32, |m, (lo, hi)| m.max(lo.abs()).max(hi.abs()));
            assert!((got - level).abs() < 1e-6, "{channels:?} shows as {got}, not {level}");
        }
    }

    /// A column that covers several peaks takes the lowest and the highest of them; one narrower than a peak sits on the
    /// line between its neighbours, so a close zoom shows a slope and not steps.
    #[test]
    fn a_column_takes_the_loudest_peak_or_the_slope_between_two() {
        let list = [(-0.2, 0.1), (-0.1, 0.6), (-0.4, 0.2), (0.0, 0.0)];
        assert_eq!(span_over(&list, 0.0, 3.0), (-0.4, 0.6));
        assert_eq!(span_over(&list, 3.0, 0.0), (-0.4, 0.6), "a reversed clip reads its media backwards");
        let close: Vec<f32> = (0..=4).map(|i| 0.5 + f64::from(i) * 0.25).map(|at| span_over(&list, at - 0.05, at + 0.05).1).collect();
        for (got, want) in close.iter().zip([0.1, 0.225, 0.35, 0.475, 0.6]) {
            assert!((got - want).abs() < 1e-3, "{close:?}");
        }
        // read through the coarse list, a span of many peaks gives what reading every peak gives
        let long: Vec<(f32, f32)> = (0..1_000).map(|i| (-((i * 37 % 101) as f32) / 101.0, ((i * 53 % 97) as f32) / 97.0)).collect();
        let coarse: Vec<(f32, f32)> = long.chunks(COARSE).map(|g| g.iter().fold((0.0, 0.0), |(l, h): (f32, f32), (lo, hi)| (l.min(*lo), h.max(*hi)))).collect();
        for (from, to) in [(0.0, 1_000.0), (3.5, 700.2), (63.9, 192.1), (64.0, 192.0), (900.0, 1_200.0), (700.0, 10.0), (-50.0, 400.0), (5.0, 9.0)] {
            assert_eq!(span_coarse(&long, &coarse, from, to), span_over(&long, from, to), "{from} to {to}");
        }
        assert_eq!(span_over(&list, 9.0, 12.0), (0.0, 0.0), "past the media's end there is no sound");
    }

    /// Centred, the shape goes as far above and below the middle of the clip as the sound does; otherwise it stands on
    /// the clip's bottom edge, as high as the louder side.
    #[test]
    fn a_column_lies_about_the_middle_or_stands_on_the_bottom() {
        let area = Rect::from_min_max(pos2(0.0, 10.0), pos2(50.0, 50.0));
        assert_eq!(column(area, (-0.5, 0.5), true, 0.5), (20.0, 40.0));
        assert_eq!(column(area, (-1.0, 0.5), true, 0.5), (20.0, 50.0));
        assert_eq!(column(area, (-3.0, 3.0), true, 0.5), (10.0, 50.0));
        assert_eq!(column(area, (-0.5, 0.25), false, 0.5), (30.0, 50.0));
        // a line through single samples is as thick as a hairline, wherever it runs
        assert_eq!(column(area, (0.5, 0.5), true, 0.5), (19.75, 20.25));
        // silence is a thin line, not a hole in the clip
        assert_eq!(column(area, (0.0, 0.0), true, 0.5), (29.75, 30.25));
        assert_eq!(column(area, (0.0, 0.0), false, 0.5), (49.5, 50.0));
    }

    /// A waveform is as high as its sound is loud: two recordings 20 dB apart look it, and the boost of quiet ones is
    /// a choice that never lowers a loud one.
    #[test]
    fn a_waveform_shows_the_level_that_is_heard() {
        let height = |peak: f32, clip_db: f64, boost: bool| peak * waveform_display_gain(peak, peak, clip_db, boost);
        for peak in [1.0, 0.5, 0.1, 0.003] {
            assert!((height(peak, 0.0, false) - peak).abs() < 1e-6, "{peak} shows as {}", height(peak, 0.0, false));
        }
        assert!((height(0.5, -6.020_6, false) - 0.25).abs() < 1e-4, "the clip's gain counts");
        assert!((height(0.5, 0.0, true) - 1.0).abs() < 1e-6 && (height(0.1, 0.0, true) - 0.398_107).abs() < 1e-5);
        assert!((height(1.4, 0.0, true) - 1.4).abs() < 1e-6);
    }

    /// The decibel scale keeps the side of the middle a level is on.
    #[test]
    fn the_decibel_scale_keeps_the_sign() {
        assert_eq!(on_scale(1.0, true), 1.0);
        assert_eq!(on_scale(-1.0, true), -1.0);
        assert!((on_scale(-0.0631, true) + 0.5).abs() < 1e-3, "−24 dB is half way");
        assert_eq!(on_scale(0.001, true), 0.0, "under −48 dB there is nothing");
        assert_eq!(on_scale(-0.25, false), -0.25);
    }

    /// A file's peaks are read from the media cache, and its sound only when they are not there, when the file changed
    /// or when Generate Audio Waveform asks for them anew; a read that broke off is not kept.
    #[test]
    fn a_files_peaks_are_read_from_the_media_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voice.wav");
        std::fs::write(&path, b"a recording").unwrap();
        let reader = filmcraft_engine::Services::reader(&filmcraft_engine::FsServices, &path.to_string_lossy()).unwrap().unwrap();
        let request = filmcraft_engine::peak_cache::Request {
            cache: dir.path().join("Media Cache"),
            path: path.to_string_lossy().into_owned(),
            read_as: {
                let meta = std::fs::metadata(&path).unwrap();
                filmcraft_project::FileStamp::new(meta.len(), meta.modified().unwrap())
            },
            identity: filmcraft_engine::relink::identity_of_reader(&*reader).unwrap(),
            stream: 0,
            duration: 48,
            channels: Vec::new(),
        };
        // a read that ends with the whole sound, or breaks off after these peaks
        let peaks = |reuse: bool, level: f32, whole: bool| {
            let mut decoded = false;
            let read = || {
                decoded = true;
                let peaks = vec![(-level, level)];
                if whole { ScanResult::Made(peaks) } else { ScanResult::Retry { peaks, next: 256 } }
            };
            let list = match cached_peaks(Some(&request), reuse, &filmcraft_engine::FsServices, true, read) {
                ScanResult::Made(list) => Some(list),
                _ => None,
            };
            (list, decoded)
        };
        assert_eq!(peaks(true, 0.1, false), (None, true), "nothing is cached yet, and a read that broke off is no waveform");
        let cut = cached_peaks(Some(&request), true, &filmcraft_engine::FsServices, false, || ScanResult::Made(vec![(-0.15, 0.15)]));
        assert!(matches!(cut, ScanResult::Made(list) if list == [(-0.15, 0.15)]), "a sound cut off at the most peaks shows what was read");
        assert_eq!(peaks(true, 0.2, true), (Some(vec![(-0.2, 0.2)]), true), "neither was kept");
        assert_eq!(peaks(true, 0.3, true), (Some(vec![(-0.2, 0.2)]), false), "the cached peaks, without decoding");
        assert_eq!(peaks(false, 0.4, true), (Some(vec![(-0.4, 0.4)]), true), "Generate Audio Waveform reads the sound again");
        assert_eq!(peaks(true, 0.5, true), (Some(vec![(-0.4, 0.4)]), false), "and puts what it read in the cache");
        std::fs::write(&path, b"another recording").unwrap();
        assert_eq!(peaks(true, 0.6, true), (Some(vec![(-0.6, 0.6)]), true), "the file changed");
    }

    /// The waveform stands out from the clip under it, whether the label colour is dark or bright.
    #[test]
    fn the_waveform_stands_out_from_its_clip() {
        use craft::theme::{Rgba, contrast_ratio};
        let ratio = |a: Color32, b: Color32| contrast_ratio(Rgba(a.to_array()), Rgba(b.to_array()));
        let shipped = filmcraft_project::Label::ALL.map(|l| {
            let [r, g, b] = l.rgb();
            Color32::from_rgb(r, g, b)
        });
        // the bright end of the built-in "Bright" preset, and the extremes a custom colour reaches
        let others = [(0xe8, 0xd4, 0x22), (0x2f, 0xd6, 0x9a), (0xe3, 0x34, 0x2f), (0, 0, 0), (255, 255, 255)].map(|(r, g, b)| Color32::from_rgb(r, g, b));
        for fill in shipped.into_iter().chain(others) {
            let wave = ink(fill);
            assert!(ratio(wave, fill) >= 3.0, "{wave:?} on {fill:?}: {}", ratio(wave, fill));
        }
    }

    /// A source that fails part-way (a bad packet after the first 4-second chunk): the peaks
    /// made so far are a prefix, not the waveform, so the scan reports failure instead of
    /// handing back a list the cache would install as complete.
    struct FailsAfterFirstChunk;

    impl filmcraft_media::MediaSource for FailsAfterFirstChunk {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            static INFO: std::sync::OnceLock<filmcraft_media::MediaInfo> = std::sync::OnceLock::new();
            INFO.get_or_init(|| filmcraft_media::MediaInfo {
                name: "bad.mkv".into(),
                kind: filmcraft_media::MediaKind::Movie,
                duration: Tick(8 * TICKS_PER_SECOND),
                video: None,
                audio_streams: Vec::new(),
                container: "mkv".into(),
                start_timecode: None,
                drop_frame_timecode: false,
                file_size: None,
            })
        }
        fn video_frame(&self, _req: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::NoStream("video"))
        }
        fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            if start > 0 {
                Err(filmcraft_media::MediaError::Decode("bad packet".into()))
            } else {
                Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![vec![0.25; frames]] })
            }
        }
        fn audio_stream(&self, stream: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            let _ = stream;
            self.audio(start, frames, sample_rate)
        }
    }

    #[test]
    fn a_read_failure_part_way_is_not_a_complete_waveform() {
        let src = FailsAfterFirstChunk;
        assert!(matches!(source_peaks_outcome(&src, 0, Tick(8 * TICKS_PER_SECOND)), ScanResult::Failed), "the prefix must not pass as the whole waveform");
        assert!(matches!(source_peaks_outcome(&src, 0, Tick(TICKS_PER_SECOND)), ScanResult::Made(_)), "a fully covered span still reads");
    }

    /// A source counting its chunk reads and failing after the first: repeated requests
    /// through the real queue decode the first chunk once, settle, and only rescan
    /// after `forget` (the user's regeneration).
    struct CountingFail {
        info: filmcraft_media::MediaInfo,
        chunks: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl filmcraft_media::MediaSource for CountingFail {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.info
        }
        fn video_frame(&self, _req: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::NoStream("video"))
        }
        fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.chunks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if start > 0 {
                Err(filmcraft_media::MediaError::Decode("bad packet".into()))
            } else {
                Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![vec![0.25; frames]] })
            }
        }
        fn audio_stream(&self, _stream: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.audio(start, frames, sample_rate)
        }
    }

    #[test]
    fn a_failing_scan_is_not_resubmitted_until_forgotten() {
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let chunks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let src = Arc::new(CountingFail {
            info: filmcraft_media::MediaInfo {
                name: "bad.mkv".into(),
                kind: filmcraft_media::MediaKind::Movie,
                duration: Tick(8 * TICKS_PER_SECOND),
                video: None,
                audio_streams: Vec::new(),
                container: "mkv".into(),
                start_timecode: None,
                drop_frame_timecode: false,
                file_size: None,
            },
            chunks: chunks.clone(),
        });
        let mut cache = PeakCache::default();
        let key = ((ItemId(9), 0), None);
        let identity = ScanIdentity::for_test("bad.mkv");
        let dur = Tick(8 * TICKS_PER_SECOND);
        // three requests, as three repaints would make: only the first scans
        for _ in 0..3 {
            if cache.scan_settled(key, &identity) {
                continue;
            }
            let job_src = src.clone();
            let job_identity = identity.clone();
            cache.lane.ready(&ctx).unwrap().submit(key, Priority::VISIBLE, move |_| match source_peaks_outcome(&*job_src, 0, dur) {
                ScanResult::Made(list) => PeakJobResult::Made(Made { list, from: None, identity: Some(job_identity.clone()) }),
                ScanResult::Retry { peaks, next } => PeakJobResult::Retry { identity: job_identity, peaks, next },
                ScanResult::Failed => PeakJobResult::Failed { identity: Some(job_identity) },
            });
            let PeakCache { shown, made_from, failed, partial, lane, .. } = &mut cache;
            let queue = lane.existing().unwrap();
            while let Some(done) = queue.try_recv() {
                take(shown, made_from, failed, partial, done.key, done.result);
            }
        }
        assert_eq!(chunks.load(std::sync::atomic::Ordering::SeqCst), 2, "one scan (two chunks), then settled: no rescan loop, no partial waveform cached");
        assert!(cache.get(key.0).is_none());
        cache.forget(ItemId(9));
        assert!(!cache.scan_settled(key, &identity), "regeneration clears the settlement");
    }

    /// A source that defers its first read once because the bytes are still arriving
    /// (`pending::would_block`) and succeeds afterwards: the scan must retry without
    /// anything being settled, and once data has arrived produce a complete waveform.
    struct PendingOnceDirect {
        info: filmcraft_media::MediaInfo,
        pending_first: std::sync::atomic::AtomicBool,
    }

    impl filmcraft_media::MediaSource for PendingOnceDirect {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.info
        }
        fn video_frame(&self, _req: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::NoStream("video"))
        }
        fn audio(&self, _start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![vec![0.25; frames]] })
        }
        fn audio_stream(&self, _stream: usize, _start: i64, _frames: usize, _sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            if self.pending_first.swap(false, std::sync::atomic::Ordering::SeqCst) {
                // mark + WouldBlock + error, as `filmcraft_media::pending::would_block` produces
                let _err = filmcraft_media::pending::would_block();
                return Err(filmcraft_media::MediaError::Io("media data is still loading".into()));
            }
            self.audio(0, _frames, _sample_rate)
        }
    }

    #[test]
    fn a_pending_once_read_retries_and_completes_without_settling() {
        let info = filmcraft_media::MediaInfo {
            name: "web.wav".into(),
            kind: filmcraft_media::MediaKind::AudioOnly,
            duration: Tick(TICKS_PER_SECOND),
            video: None,
            audio_streams: Vec::new(),
            container: "wav".into(),
            start_timecode: None,
            drop_frame_timecode: false,
            file_size: None,
        };
        let src = PendingOnceDirect { info, pending_first: std::sync::atomic::AtomicBool::new(true) };
        let dur = Tick(TICKS_PER_SECOND);
        // first attempt: pending on the first read -> Retry, nothing settled, nothing made
        let (peaks, next) = match source_peaks_outcome(&src, 0, dur) {
            ScanResult::Retry { peaks, next } => (peaks, next),
            _ => panic!("first attempt defers"),
        };
        let (mut shown, mut made_from, mut failed, mut partial) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        let key = ((ItemId(11), 0), None);
        let identity = ScanIdentity::for_test("web.wav");
        take(&mut shown, &mut made_from, &mut failed, &mut partial, key, PeakJobResult::Retry { identity: identity.clone(), peaks, next });
        assert!(!failed.contains_key(&key), "a pending read must not settle");
        assert!(!shown.contains_key(&key), "no partial waveform");
        assert!(partial.contains_key(&key), "the (empty) progress is retained privately");
        // next attempt, after the data arrived: complete waveform, no manual retry
        match source_peaks_outcome(&src, 0, dur) {
            ScanResult::Made(list) => {
                assert!(!list.is_empty());
                take(&mut shown, &mut made_from, &mut failed, &mut partial, key, PeakJobResult::Made(Made { list, from: None, identity: Some(identity) }));
                assert!(shown.contains_key(&key), "a pending-then-served read produces a complete waveform");
                assert!(!failed.contains_key(&key));
                assert!(!partial.contains_key(&key), "completion drops the retained progress");
            }
            _ => panic!("second attempt completes"),
        }
    }

    /// A permanently failed scan settles its key (no resubmission churn) until a success clears it.
    #[test]
    fn a_failed_scan_settles_until_a_success_clears_it() {
        let (mut shown, mut made_from, mut failed, mut partial) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        let key = ((ItemId(9), 0), None);
        let identity = ScanIdentity::for_test("bad.mkv");
        take(&mut shown, &mut made_from, &mut failed, &mut partial, key, PeakJobResult::Failed { identity: Some(identity.clone()) });
        assert!(failed.contains_key(&key), "the failure is recorded");
        assert!(!shown.contains_key(&key), "nothing is put on show");
        take(&mut shown, &mut made_from, &mut failed, &mut partial, key, PeakJobResult::Retry { identity: identity.clone(), peaks: vec![], next: 0 });
        assert!(failed.contains_key(&key), "a retryable read leaves an existing settlement as it was");
        take(
            &mut shown,
            &mut made_from,
            &mut failed,
            &mut partial,
            key,
            PeakJobResult::Made(Made { list: vec![(-0.5, 0.5)], from: None, identity: Some(identity) }),
        );
        assert!(!failed.contains_key(&key), "a success clears the settlement");
        assert!(shown.contains_key(&key), "the made peaks are on show");
    }

    /// Forgetting an item's peaks (Generate Audio Waveform) also drops a result that finished but was not taken yet,
    /// so the next pump does not put the old peaks back; other items' results still arrive.
    #[test]
    fn forget_drops_a_finished_result_not_yet_taken() {
        let ctx = egui::Context::default();
        // jobs run as they are submitted, so both have finished before the forget
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let mut cache = PeakCache::default();
        let (old, other) = (((ItemId(7), 0), None), ((ItemId(8), 0), None));
        {
            let queue = cache.lane.ready(&ctx).expect("a queue on the context's host");
            for key in [old, other] {
                queue.submit(key, Priority::VISIBLE, |_| PeakJobResult::Made(Made { list: vec![(-0.5, 0.5)], from: None, identity: None }));
            }
        }
        cache.forget(old.0.0);
        let PeakCache { shown, made_from, failed, partial, lane, .. } = &mut cache;
        if let Some(queue) = lane.existing() {
            while let Some(done) = queue.try_recv() {
                take(shown, made_from, failed, partial, done.key, done.result);
            }
        }
        assert!(cache.get(old.0).is_none(), "the forgotten item's finished result is gone");
        assert!(cache.get(other.0).is_some(), "another item's result is kept");
    }

    /// Generate Audio Waveform reads a sound anew once. When that read has made its peaks, later reads of it take the
    /// media cache again; a read that only waits for its data, and a stream of the item not read yet, do not count.
    #[test]
    fn a_sound_read_anew_once_is_taken_from_the_media_cache_again() {
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let mut cache = PeakCache::default();
        let (key, other_stream) = (((ItemId(7), 0), None), ((ItemId(7), 1), None));
        let finish = |cache: &mut PeakCache, result: PeakJobResult| {
            cache.lane.ready(&ctx).expect("a queue on the context's host").submit(key, Priority::VISIBLE, move |_| result);
            cache.take_finished(|_| true);
        };
        assert!(cache.reuses(key), "an item nobody asked to read anew takes the media cache");
        cache.forget(key.0.0);
        assert!(!cache.reuses(key) && !cache.reuses(other_stream), "Generate Audio Waveform reads every stream of the item anew");
        finish(&mut cache, PeakJobResult::Retry { identity: ScanIdentity::for_test("voice.wav"), peaks: Vec::new(), next: 0 });
        assert!(!cache.reuses(key), "a read that waits for its data has not read the sound anew yet");
        finish(&mut cache, PeakJobResult::Made(Made { list: vec![(-0.5, 0.5)], from: None, identity: None }));
        assert!(cache.reuses(key), "the sound was read anew: the next read of it takes the media cache again");
        assert!(!cache.reuses(other_stream), "a stream that was not read yet is still read anew");
        cache.forget(key.0.0);
        assert!(!cache.reuses(key), "asking again reads it again");
    }

    /// A deferral mark left by an earlier scan on this (reused) worker thread must not
    /// turn a later permanent failure into a retry: each scan consumes the stale mark
    /// on entry, so only its own reads count.
    #[test]
    fn a_stale_pending_mark_does_not_turn_a_permanent_failure_into_a_retry() {
        let info = filmcraft_media::MediaInfo {
            name: "web.wav".into(),
            kind: filmcraft_media::MediaKind::AudioOnly,
            duration: Tick(TICKS_PER_SECOND),
            video: None,
            audio_streams: Vec::new(),
            container: "wav".into(),
            start_timecode: None,
            drop_frame_timecode: false,
            file_size: None,
        };
        let pending = PendingOnceDirect { info, pending_first: std::sync::atomic::AtomicBool::new(true) };
        assert!(matches!(source_peaks_outcome(&pending, 0, Tick(TICKS_PER_SECOND)), ScanResult::Retry { .. }));
        assert!(filmcraft_media::pending::is_set(), "the deferral left its mark set");
        let failing = FailsAfterFirstChunk;
        assert!(
            matches!(source_peaks_outcome(&failing, 0, Tick(8 * TICKS_PER_SECOND)), ScanResult::Failed),
            "a permanent failure after a stale mark still fails, not retries"
        );
    }

    /// A source counting its chunk reads and deferring once at the second chunk
    /// (bytes still arriving): the retry resumes from the retained prefix instead of
    /// restarting at sample zero, and completes without manual regeneration.
    struct PendingAtSecondChunk {
        info: filmcraft_media::MediaInfo,
        chunks: Arc<std::sync::atomic::AtomicUsize>,
        deferred: std::sync::atomic::AtomicBool,
        level: f32,
    }

    impl filmcraft_media::MediaSource for PendingAtSecondChunk {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.info
        }
        fn video_frame(&self, _req: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::NoStream("video"))
        }
        fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.chunks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if start > 0 && self.deferred.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let _err = filmcraft_media::pending::would_block();
                return Err(filmcraft_media::MediaError::Io("media data is still loading".into()));
            }
            Ok(filmcraft_frame::AudioBuffer { sample_rate, channels: vec![vec![self.level; frames]] })
        }
        fn audio_stream(&self, _stream: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            self.audio(start, frames, sample_rate)
        }
    }

    #[test]
    fn a_deferred_scan_resumes_from_retained_progress() {
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let chunks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let src = Arc::new(PendingAtSecondChunk {
            info: filmcraft_media::MediaInfo {
                name: "web.wav".into(),
                kind: filmcraft_media::MediaKind::AudioOnly,
                duration: Tick(8 * TICKS_PER_SECOND),
                video: None,
                audio_streams: Vec::new(),
                container: "wav".into(),
                start_timecode: None,
                drop_frame_timecode: false,
                file_size: None,
            },
            chunks: chunks.clone(),
            deferred: std::sync::atomic::AtomicBool::new(true),
            level: 0.25,
        });
        let mut cache = PeakCache::default();
        let key = ((ItemId(10), 0), None);
        let identity = ScanIdentity::for_test("web.wav");
        let dur = Tick(8 * TICKS_PER_SECOND);
        // requests as repaints would make them: the first defers at chunk 2, the next resumes and completes
        for _ in 0..3 {
            if cache.scan_settled(key, &identity) || cache.get(key.0).is_some() {
                continue;
            }
            let resume = retained_resume(&cache.partial, key, &identity);
            let job_src = src.clone();
            let job_identity = identity.clone();
            cache.lane.ready(&ctx).unwrap().submit(key, Priority::VISIBLE, move |_| match source_peaks_outcome_from(&*job_src, 0, dur, resume) {
                ScanResult::Made(list) => PeakJobResult::Made(Made { list, from: None, identity: Some(job_identity.clone()) }),
                ScanResult::Retry { peaks, next } => PeakJobResult::Retry { identity: job_identity, peaks, next },
                ScanResult::Failed => PeakJobResult::Failed { identity: Some(job_identity) },
            });
            let PeakCache { shown, made_from, failed, partial, lane, .. } = &mut cache;
            let queue = lane.existing().unwrap();
            while let Some(done) = queue.try_recv() {
                take(shown, made_from, failed, partial, done.key, done.result);
            }
        }
        // chunk reads: first chunk once, second chunk deferred once then served = 3, not 4 (no restart from zero)
        assert_eq!(chunks.load(std::sync::atomic::Ordering::SeqCst), 3, "the retry resumes at chunk 2 instead of rescanning from sample zero");
        let peaks = cache.get(key.0).expect("a complete waveform after the deferral resolves");
        assert_eq!(peaks.len(), 8 * 48_000 / 256, "the whole span, nothing lost");
        assert!(!cache.scan_settled(key, &identity));
        assert!(!cache.partial.contains_key(&key), "completion drops the retained progress");
    }

    /// A scan deferred on one file, then the same item relinked to another file (same duration
    /// and size): the retry must not resume the old file's retained prefix into the new file.
    /// The finished peaks come only from the new source, read from sample zero.
    #[test]
    fn a_deferred_scan_relinked_to_another_source_restarts_on_the_new_source() {
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let info = |name: &str| filmcraft_media::MediaInfo {
            name: name.into(),
            kind: filmcraft_media::MediaKind::AudioOnly,
            duration: Tick(8 * TICKS_PER_SECOND),
            video: None,
            audio_streams: Vec::new(),
            container: "wav".into(),
            start_timecode: None,
            drop_frame_timecode: false,
            file_size: None,
        };
        let old_chunks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let old_src = Arc::new(PendingAtSecondChunk {
            info: info("old.wav"),
            chunks: old_chunks.clone(),
            deferred: std::sync::atomic::AtomicBool::new(true),
            level: 0.25,
        });
        let new_chunks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let new_src = Arc::new(PendingAtSecondChunk {
            info: info("new.wav"),
            chunks: new_chunks.clone(),
            deferred: std::sync::atomic::AtomicBool::new(false),
            level: 0.75,
        });
        let old_identity = ScanIdentity::for_test("old.wav");
        let new_identity = ScanIdentity::for_test("new.wav");
        let mut cache = PeakCache::default();
        let key = ((ItemId(12), 0), None);
        let dur = Tick(8 * TICKS_PER_SECOND);
        // the item as successive passes see it: first on the old file, then relinked to the new one
        for (job_src, identity) in [(old_src.clone(), old_identity.clone()), (new_src.clone(), new_identity.clone())] {
            let resume = retained_resume(&cache.partial, key, &identity);
            let job_identity = identity.clone();
            cache.lane.ready(&ctx).unwrap().submit(key, Priority::VISIBLE, move |_| match source_peaks_outcome_from(&*job_src, 0, dur, resume) {
                ScanResult::Made(list) => PeakJobResult::Made(Made { list, from: None, identity: Some(job_identity.clone()) }),
                ScanResult::Retry { peaks, next } => PeakJobResult::Retry { identity: job_identity, peaks, next },
                ScanResult::Failed => PeakJobResult::Failed { identity: Some(job_identity) },
            });
            let PeakCache { shown, made_from, failed, partial, lane, .. } = &mut cache;
            let queue = lane.existing().unwrap();
            while let Some(done) = queue.try_recv() {
                take(shown, made_from, failed, partial, done.key, done.result);
            }
        }
        assert_eq!(old_chunks.load(std::sync::atomic::Ordering::SeqCst), 2, "the old file was read up to its deferral, then left");
        assert_eq!(new_chunks.load(std::sync::atomic::Ordering::SeqCst), 2, "the new file was read from sample zero, both chunks");
        let peaks = cache.get(key.0).expect("a complete waveform from the relinked source");
        assert_eq!(peaks.len(), 8 * 48_000 / 256, "the whole span");
        assert!(peaks.iter().all(|&(_, hi)| hi == 0.75), "every peak is the new source's, none of the old file's retained prefix (0.25)");
        assert_eq!(cache.shown.get(&key).and_then(|p| p.identity.as_ref()), Some(&new_identity), "the shown peaks bind to the new source");
        assert!(!cache.partial.contains_key(&key), "completion drops the retained progress");
    }

    /// A nested sequence's peaks sit on the 48 kHz grid the painter reads at any rate: a click a minute in lands in
    /// the peak a minute in at 44.1 kHz as at 48 kHz.
    #[test]
    fn nested_peaks_keep_a_sound_in_place_at_44_1_khz() {
        for sr in [44_100u32, 48_000] {
            let click = i64::from(sr) * 60;
            let peaks =
                grid_peaks(sr, i64::from(sr) * 61, |start, n| Some(vec![(start..start + n as i64).map(|i| if i == click { 1.0 } else { 0.0 }).collect()]))
                    .unwrap();
            let at = peaks.iter().position(|(_, hi)| *hi > 0.5).expect("the click has a peak");
            assert_eq!(at, 60 * 48_000 / 256, "at {sr} Hz the click is a minute in");
            assert_eq!(peaks.len(), (61 * 48_000_usize).div_ceil(256), "61 s of peaks at {sr} Hz");
        }
    }

    #[test]
    fn a_nested_sequences_peak_key_changes_with_its_sound_and_not_without() {
        let mut s = filmcraft_engine::Session::default();
        s.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let seq_id = s.state.active_sequence.expect("the demo has an active sequence");
        let before = sequence_audio_key(&s.project, seq_id);
        assert_eq!(sequence_audio_key(&s.project, seq_id), before, "the same sequence keeps its key");
        let mut project = (*s.project).clone();
        let clip = project.sequence_mut(seq_id).and_then(|q| q.audio_tracks.iter_mut().flat_map(|t| &mut t.items).next()).expect("the demo has an audio clip");
        clip.start += Tick(TICKS_PER_SECOND);
        assert_ne!(sequence_audio_key(&project, seq_id), before, "moving a sound is a new sound");
    }

    /// The first ask for a camera not heard before is answered with the list of another: the clip is not blank while
    /// its own is mixed.
    #[test]
    fn a_camera_not_heard_before_shows_another_ones_list_until_its_own_is_made() {
        use filmcraft_project::multicam::MulticamSource;
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let project = Arc::make_mut(&mut session.project);
        let source = project.new_sequence("cameras", Default::default(), 0, 2, None);
        project.sequence_mut(source).unwrap().multicam = Some(MulticamSource { cameras: Vec::new(), audio: MulticamAudio::SwitchAudio, sync: String::new() });
        let mut app = FilmcraftApp::new(session, &ctx);
        pump_peaks(&mut app, &ctx);
        assert!(app.tl.peaks.request(&app, Some(&ctx), source, 2).is_none(), "the first ask submits the mix");
        pump_peaks(&mut app, &ctx);
        assert!(app.tl.peaks.request(&app, Some(&ctx), source, 2).is_some(), "the premise: camera 1's list is made");
        assert!(app.tl.peaks.request(&app, Some(&ctx), source, 3).is_some(), "shown while camera 2's is mixed");
        // the monitors play the source with all its tracks: no camera's list is that
        assert!(app.tl.peaks.request(&app, Some(&ctx), source, 0).is_none(), "one camera is not the whole source");
        pump_peaks(&mut app, &ctx);
        assert!(app.tl.peaks.request(&app, Some(&ctx), source, 0).is_some(), "the whole source's own list");
    }

    /// An item relinked to an unavailable source (a subclip whose parent is gone) hides the
    /// waveform cached for its old source instead of showing it again; relinking it to another
    /// source scans afresh, and only the new waveform appears.
    #[test]
    fn relinking_to_an_unavailable_source_hides_the_cached_waveform() {
        use filmcraft_project::{ItemKind, Label};
        use filmcraft_time::TimeRange;
        let ctx = egui::Context::default();
        // jobs run as they are submitted, so a pass's scan has finished before the next pump
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        let media = |s: &filmcraft_engine::Session, name: &str| s.project.items.values().find(|i| i.name == name).map(|i| i.id);
        let (first, second) =
            (media(&session, "Bars and Tone").expect("the demo's tone"), media(&session, "Universal Counting Leader").expect("the demo's leader"));
        let sub = Arc::make_mut(&mut session.project).add_item(
            "relinked",
            Label::Lavender,
            ItemKind::Subclip { parent: first, range: TimeRange::new(Tick::ZERO, Tick(TICKS_PER_SECOND)), restrict_trims: false },
            None,
        );
        let mut app = FilmcraftApp::new(session, &ctx);
        let key = (sub, 0);

        // one pass as the Timeline runs it: the pump builds the queue, the painter asks, the next pump takes the result
        pump_peaks(&mut app, &ctx);
        assert!(app.tl.peaks.request(&app, Some(&ctx), sub, 0).is_none(), "the first ask submits the scan");
        pump_peaks(&mut app, &ctx);
        let before = app.tl.peaks.get(key).expect("the subclip's waveform is cached");

        // Relink it to an unavailable source: its parent is gone, so the source lookup gives None.
        // The old waveform must be hidden, though it stays cached for the source it was made from.
        {
            let project = Arc::make_mut(&mut app.session.project);
            let ItemKind::Subclip { parent, .. } = &mut project.item_mut(sub).unwrap().kind else { panic!("still a subclip") };
            *parent = ItemId(999_999);
        }
        assert!(app.session.source_and_audio_path(sub).is_none(), "a subclip of a missing source resolves to nothing");
        assert!(app.tl.peaks.request(&app, Some(&ctx), sub, 0).is_none(), "an unavailable source shows no waveform");
        assert_eq!(app.tl.peaks.get(key).as_deref(), Some(before.as_ref()), "the old peaks stay cached, only hidden");

        // Relink it to another source: the next ask scans that one, and only its waveform appears.
        {
            let project = Arc::make_mut(&mut app.session.project);
            let ItemKind::Subclip { parent, .. } = &mut project.item_mut(sub).unwrap().kind else { panic!("still a subclip") };
            *parent = second;
        }
        assert!(app.tl.peaks.request(&app, Some(&ctx), sub, 0).is_none(), "the new source is scanned, not the old shown");
        pump_peaks(&mut app, &ctx);
        let after = app.tl.peaks.request(&app, Some(&ctx), sub, 0).expect("the new source's waveform shows");
        assert_ne!(after.as_ref(), before.as_ref(), "the waveform on show is the new source's");
    }
}
