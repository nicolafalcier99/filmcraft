use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use craft::host::queue::{JobQueue, Priority, QueueOptions};
use craft::host::{Host, Wake};
use craft::timeline::ui::ClipFace;
use craft::ui::primitives::ContentPainterCx;
use egui::{Color32, Rect, Shape, pos2};

use filmcraft_engine::peak_cache;
use filmcraft_project::{ClipId, TrackItem};
use filmcraft_time::{Tick, TimeRange};

use super::effect_waves::{EffectWaves, Shown};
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

/// One cached peak list with the largest peak in it, found once when the list arrives: scanning the whole list per clip
/// per frame cost more than drawing.
pub(super) struct Peaks {
    list: Arc<Vec<(f32, f32)>>,
    /// The lowest and highest of every [`COARSE`] peaks of `list`, for a column that stands for many of them.
    coarse: Vec<(f32, f32)>,
    max: f32,
    /// The pool's generation of the item's source the list was read from (`MediaPool::source_generation`); not used
    /// for a nested sequence, whose list goes by its content key.
    generation: u64,
}

impl Peaks {
    pub(super) fn new(list: Vec<(f32, f32)>, generation: u64) -> Self {
        let max = list.iter().fold(0f32, |m, (a, b)| m.max(a.abs()).max(b.abs()));
        let coarse = list.chunks(COARSE).map(|peaks| peaks.iter().fold((0.0, 0.0), |(l, h): (f32, f32), (lo, hi)| (l.min(*lo), h.max(*hi)))).collect();
        Peaks { list: Arc::new(list), coarse, max, generation }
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

/// What a peak job made. `from` is the content key of a nested sequence's sound the list was mixed from, `generation`
/// the pool's generation of a media item's source when the job was sent.
struct Made {
    list: Vec<(f32, f32)>,
    from: Option<u64>,
    generation: u64,
}

/// The cached waveform peaks of the Timeline's clips.
#[derive(Default)]
pub struct PeakCache {
    shown: HashMap<PeakKey, Peaks>,
    /// The content key each nested sequence's shown peaks were mixed from.
    made_from: HashMap<ItemId, u64>,
    /// The content key of each nested sequence's sound, with the session revision it was worked out for: working it
    /// out walks the whole sequence, so it is kept until the revision changes.
    seen: Mutex<HashMap<ItemId, (u64, u64)>>,
    lane: Lane<PeakKey, Option<Made>>,
    /// The items whose sound is read again whatever the media cache holds (Generate Audio Waveform).
    anew: HashSet<ItemId>,
    /// The waveform colour found for each clip colour ([`ink`]): the search is the same for every clip of a label.
    inks: Mutex<HashMap<Color32, Color32>>,
    /// The samples of the sounds shown at a close zoom.
    pub(super) samples: SampleCache,
    /// The peaks of clips whose effects change their sound.
    pub(super) effects: EffectWaves,
}

impl PeakCache {
    /// The cached peak list of `key`.
    pub fn get(&self, key: PeakKey) -> Option<Arc<Vec<(f32, f32)>>> {
        self.shown.get(&key).map(|p| p.list.clone())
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

    /// Drops one item's peaks and samples, and the jobs still making them: those waiting or running, and those that
    /// finished but were not taken yet, which the next pump would otherwise put back on show. Its peaks are then made
    /// from its sound, not from the media cache.
    pub fn forget(&mut self, item: ItemId) {
        let PeakCache { shown, made_from, seen, lane, anew, samples, effects, .. } = self;
        anew.insert(item);
        samples.forget(item);
        effects.forget(item);
        if let Some(queue) = lane.existing() {
            queue.reprioritize(|key, priority| (key.0 != item).then_some(priority));
            while let Some(done) = queue.try_recv() {
                if done.key.0 != item {
                    take(shown, made_from, done.key, done.result);
                }
            }
        }
        shown.retain(|key, _| key.0 != item);
        made_from.remove(&item);
        seen.get_mut().unwrap_or_else(|e| e.into_inner()).remove(&item);
    }

    /// Drops every cached peak list. Jobs still running finish into the dropped queue and are discarded.
    pub fn clear(&mut self) {
        *self = PeakCache::default();
    }

    /// The peaks of audio stream `stream` of `item`, submitting the job that makes them when none shows or runs. `ctx`
    /// is what a finished job wakes.
    pub(super) fn request(&self, app: &FilmcraftApp, ctx: Option<&egui::Context>, item: ItemId, stream: usize) -> Option<Arc<Vec<(f32, f32)>>> {
        self.peaks_for(app, ctx, item, stream).map(|p| p.list.clone())
    }

    /// [`request`](Self::request) with the list's largest peak, for the painter.
    pub(super) fn peaks_for(&self, app: &FilmcraftApp, ctx: Option<&egui::Context>, item: ItemId, stream: usize) -> Option<&Peaks> {
        if app.session.project.sequence(item).is_some() {
            return self.request_sequence(app, ctx, item);
        }
        let key = (item, stream);
        // The list on show is the item's sound while the pool still reads the source it was made from. A file that
        // changed on disk and was read again, or a relink, is another sound: its list is made again, and until it is
        // here the old one stays on show (as a nested sequence's does).
        let generation = self.source_generation(app, item);
        let have = self.shown.get(&key);
        if have.is_some_and(|p| p.generation == generation) {
            return have;
        }
        let Some(queue) = self.lane.existing() else { return have };
        if queue.contains(&key) {
            return have;
        }
        // No source: try again on a later pass instead of leaving the item pending forever.
        let Some(src) = app.session.source(item) else { return have };
        let dur = src.info().duration;
        let wake = ctx.map(Repaint::of);
        // the offline slate's silence is not the file's sound
        let request = if src.is_offline_slate() { None } else { app.session.peak_request(item, stream, &src) };
        let (reuse, services) = (!self.anew.contains(&item), app.session.services.clone());
        queue.submit(key, Priority::VISIBLE, move |_| {
            let _wake = wake;
            Some(Made { list: cached_peaks(request.as_ref(), reuse, &*services, || source_peaks(&*src, stream, dur)), from: None, generation })
        });
        have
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

    /// Peaks of a nested sequence's mix, in the same form as a media item's. They are mixed in the background, and again
    /// whenever the sequence's sound changes; until the new ones are ready the old ones stay on show.
    fn request_sequence(&self, app: &FilmcraftApp, ctx: Option<&egui::Context>, item: ItemId) -> Option<&Peaks> {
        let content = self.sequence_content(app, item);
        let key = (item, 0);
        let have = self.shown.get(&key);
        if have.is_some() && self.made_from.get(&item) == Some(&content) {
            return have;
        }
        let Some(queue) = self.lane.existing() else { return have };
        if queue.contains(&key) {
            return have;
        }
        let project = app.session.project.clone();
        let provider = app.session.media.provider(project.clone(), app.session.services.clone());
        let wake = ctx.map(Repaint::of);
        queue.submit(key, Priority::VISIBLE, move |_| {
            let _wake = wake;
            let seq = project.sequence(item)?;
            let sr = seq.settings.sample_rate.max(1);
            let samples = seq.duration().to_units_floor(i64::from(sr)).max(0);
            let list = grid_peaks(sr, samples, |start, n| {
                let buf = filmcraft_render::audio::mix_sequence(&project, seq, start, n, &provider);
                (!buf.channels.is_empty()).then_some(buf.channels)
            })?;
            Some(Made { list, from: Some(content), generation: 0 })
        });
        have
    }
}

/// Takes the finished peak jobs into the cache; once per pass before the Timeline is shown (`clips::pump`).
pub(super) fn pump_peaks(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let PeakCache { shown, made_from, lane, .. } = &mut app.tl.peaks;
    let Some(queue) = lane.ready(ctx) else { return };
    // without threads (wasm32) the queue runs nothing by itself: one job a pass
    #[cfg(target_arch = "wasm32")]
    queue.run_inline(1);
    while let Some(done) = queue.try_recv() {
        take(shown, made_from, done.key, done.result);
    }
}

/// Puts a finished peak job's list on show.
fn take(shown: &mut HashMap<PeakKey, Peaks>, made_from: &mut HashMap<ItemId, u64>, key: PeakKey, made: Option<Made>) {
    let Some(made) = made else { return };
    shown.insert(key, Peaks::new(made.list, made.generation));
    if let Some(from) = made.from {
        made_from.insert(key.0, from);
    }
}

/// Paints the waveform of `it`, shown over `range` of the timeline, in the picture of `face`, inside `visible`: the lower
/// part of the clip under the name band. One shape stands for every channel, at the clip's Volume, in a lighter tone of
/// the clip's colour, one column a device pixel, drawn from `peaks` and at a close zoom from the
/// samples themselves, or from `effects`, the clip's sound after its audio effects, as far as that goes. The columns are
/// counted from the clip's head, so a scroll moves the shape without reshaping it.
pub(super) fn paint(
    app: &FilmcraftApp,
    cx: &ContentPainterCx<'_>,
    face: &ClipFace,
    visible: Rect,
    (it, range): (&TrackItem, TimeRange),
    peaks: &Peaks,
    effects: Option<Shown<'_>>,
) {
    let extras = &app.ui.extras;
    let body = face.picture;
    let area = Rect::from_min_max(pos2(body.min.x + 1.0, body.min.y), pos2(body.max.x - 1.0, body.max.y - 1.0));
    let shown = visible.intersect(area);
    let per_second = face.view.points_per_second;
    if shown.width() <= 0.0 || shown.height() <= 0.0 || per_second <= 0.0 {
        return;
    }
    let ctx = cx.painter.ctx();
    let step = 1.0 / ctx.pixels_per_point().max(0.1);
    let gain = waveform_display_gain(effects.map_or(peaks.max, |e| e.wave.peaks.max), it.gain_db, extras.boosted_waveforms);
    // a column's time is counted in f64 from the view's start: the body's left edge can be too far off for an f32
    let head = (range.start - face.view.start).seconds();
    let width = f64::from(step) / per_second;
    // a column past each side, so the shape runs on under the clip rectangle instead of ending inside it
    let column_at = |x: f32| (f64::from(x - face.lane_left) / per_second - head) / width;
    let (first, last) = (column_at(shown.min.x).floor() as i64 - 1, column_at(shown.max.x).ceil() as i64 + 1);
    // while a gesture stretches the clip its item keeps its length, and the sound stretches with the body
    let stretch = it.duration.seconds() / range.duration.seconds().max(1e-9);
    let time_at = |k: i64| it.start + Tick::from_seconds_f64(k as f64 * width * stretch);
    let media_at = |k: i64| it.source_time_at(time_at(k)).seconds();
    let cache = &app.tl.peaks.samples;
    let close = |from: f64, to: f64| (to - from).abs() < CLOSE;
    // where a column begins in the clip's sound after its effects, which counts from the clip's start
    let wave_at = |k: i64| effects.map(|e| e.wave.position(it, time_at(k)));
    let samples = match (effects, wave_at(first), wave_at(first + 1), wave_at(last + 1)) {
        (Some(e), Some(from), Some(next), Some(to)) => close(from, next).then(|| cache.request_clip(app, ctx, e, from.min(to)..=from.max(to))).flatten(),
        _ if close(media_at(first), media_at(first + 1)) => {
            let (from, to) = (media_at(first), media_at(last + 1));
            cache.request(app, ctx, it.item, it.audio_stream, from.min(to)..=from.max(to))
        }
        _ => None,
    };
    // single samples make a line, which a hairline on a dense display would leave too faint
    let thin = if samples.is_some() { step.max(1.0) } else { step };
    // what is the same for every column is found once: the clip's Volume (one gain unless it has keyframes), and where
    // a column begins, which is where the one before it ended
    let volume = crate::panels::timeline_volume::waveform_gain(it);
    let mut from = (media_at(first), wave_at(first));
    let columns: Vec<[f32; 3]> = (first..=last)
        .map(|k| {
            let to = (media_at(k + 1), wave_at(k + 1));
            let read = |peaks: &Peaks, samples: Option<Samples<'_>>, from: f64, to: f64| {
                samples.and_then(|samples| samples.span(from, to)).unwrap_or_else(|| peaks.span(from, to))
            };
            let (low, high) = match (effects, from.1, to.1) {
                (Some(e), Some(from), Some(to)) if e.wave.covers(from, to) => read(&e.wave.peaks, samples, from, to),
                // a clip just made longer has no sound after its effects there yet
                (Some(_), ..) => read(peaks, None, from.0, to.0),
                _ => read(peaks, samples, from.0, to.0),
            };
            from = to;
            let gain = volume(time_at(k)) * gain;
            let on_scale = |level: f32| on_scale(level * gain, extras.dynamic_waveforms);
            let (top, bottom) = column(area, (on_scale(low), on_scale(high)), extras.centered_waveforms, thin);
            [face.lane_left + ((head + (k as f64 + 0.5) * width) * per_second) as f32, top, bottom]
        })
        .collect();
    cx.clipped(shown, |cx| cx.data_shapes([Shape::from(strip(&columns, app.tl.peaks.ink(face.fill.0)))]));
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
fn waveform_display_gain(source_peak: f32, clip_gain_db: f64, boost_quiet: bool) -> f32 {
    const MAX_BOOST: f32 = 3.981_072; // +12 dB
    let boost = if boost_quiet { (1.0 / source_peak.max(1e-9)).clamp(1.0, MAX_BOOST) } else { 1.0 };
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
/// channel from `start`, on the grid media peaks use: one per 256 samples at 48 kHz, whatever the rate. Peak `k` holds the samples from `k·256·sr/48000` to the next
/// peak's, so a painter that reads 256/48000 s a peak finds a sound where it is at 44.1 kHz too, not later and later.
/// `None` when a read fails.
pub(super) fn grid_peaks(sr: u32, samples: i64, mut read: impl FnMut(i64, usize) -> Option<Vec<Vec<f32>>>) -> Option<Vec<(f32, f32)>> {
    let sr = u64::from(sr.max(1));
    let edge = |k: u64| k.saturating_mul(256).saturating_mul(sr) / 48_000;
    let total = u64::try_from(samples).unwrap_or(0).min(edge(MAX_PEAKS as u64));
    let chunk = edge(750).max(1);
    let mut out = Vec::with_capacity(usize::try_from(total / edge(1).max(1) + 1).unwrap_or(0).min(INITIAL_PEAKS));
    let (mut spans, mut next, mut at) = (Spans::default(), edge(1).max(1), 0u64);
    while at < total {
        let n = chunk.min(total - at);
        let block = read(i64::try_from(at).ok()?, usize::try_from(n).ok()?)?;
        let end = at + n;
        let mut done = 0usize;
        while at < end {
            if at >= next {
                out.push(spans.finish());
                next = edge(out.len() as u64 + 1).max(next + 1);
            }
            let run = usize::try_from(next.min(end) - at).ok()?;
            for (c, samples) in block.iter().enumerate() {
                // a short read is silence where it falls short
                spans.take(c, samples.get(done..(done + run).min(samples.len())).unwrap_or_default());
            }
            done += run;
            at += run as u64;
        }
    }
    if total > 0 {
        out.push(spans.finish());
    }
    Some(out)
}

/// Min/max peaks (one per 256 samples at 48 kHz) of audio stream `stream` of `src`, `dur` long, averaged over
/// its channels, and whether the sound was read to its end.
fn source_peaks(src: &dyn filmcraft_media::MediaSource, stream: usize, dur: Tick) -> (Vec<(f32, f32)>, bool) {
    first_peaks(src, stream, dur, MAX_PEAKS)
}

/// [`source_peaks`], at most `limit` of them: a longer sound is not read to its end.
fn first_peaks(src: &dyn filmcraft_media::MediaSource, stream: usize, dur: Tick, limit: usize) -> (Vec<(f32, f32)>, bool) {
    let sr = 48_000u32;
    let wanted = dur.to_units_floor(sr as i64).max(0);
    // clamp in i64 before narrowing, and saturate so the limit itself fits a 32-bit usize
    let total = wanted.min(limit.saturating_mul(256) as i64) as usize;
    let mut out = Vec::with_capacity((total / 256 + 1).min(INITIAL_PEAKS));
    let chunk = 48_000 * 4;
    let mut s = 0usize;
    while s < total {
        let n = chunk.min(total - s);
        match src.audio_stream(stream, s as i64, n, sr) {
            Ok(buf) => {
                let mut spans = Spans::default();
                let frames = buf.channels.iter().map(Vec::len).max().unwrap_or(0);
                for at in (0..frames).step_by(256) {
                    for (c, samples) in buf.channels.iter().enumerate() {
                        spans.take(c, samples.get(at..(at + 256).min(samples.len())).unwrap_or_default());
                    }
                    out.push(spans.finish());
                }
            }
            Err(_) => return (out, false),
        }
        s += n;
    }
    (out, total as i64 == wanted)
}

/// The peaks of a file's sound: those the media cache holds for `request` (unless `reuse` is off), else those `read`
/// makes, which are put in the cache when the sound was read whole and the file did not change meanwhile.
fn cached_peaks(
    request: Option<&peak_cache::Request>,
    reuse: bool,
    services: &dyn filmcraft_engine::Services,
    read: impl FnOnce() -> (Vec<(f32, f32)>, bool),
) -> Vec<(f32, f32)> {
    let key = request.and_then(|request| request.key(services));
    if reuse
        && let (Some(request), Some(key)) = (request, &key)
        && let Some(list) = peak_cache::load(&request.cache, key)
    {
        return list;
    }
    let (list, whole) = read();
    if whole
        && let (Some(request), Some(key)) = (request, key)
        && request.key(services).as_ref() == Some(&key)
        && let Err(e) = peak_cache::store(&request.cache, &key, &list)
    {
        log::warn!("waveform cache: {}: {e}", request.cache.display());
    }
    list
}

/// Waveform peaks of audio stream `stream` of `item` (a clip's `audio_stream`), submitting the job that makes them when
/// none shows or runs, for a panel other than the Timeline (the monitors' waveforms). It pumps the peak queue first, as
/// the Timeline does before it draws: with the Timeline hidden nothing else builds the queue or takes its results.
pub(crate) fn request_peaks(app: &mut FilmcraftApp, ctx: &egui::Context, item: ItemId, stream: usize) -> Option<Arc<Vec<(f32, f32)>>> {
    pump_peaks(app, ctx);
    app.tl.peaks.request(app, Some(ctx), item, stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_media::Generator;
    use filmcraft_media::generators::GeneratorSource;
    use filmcraft_time::{FrameRate, TICKS_PER_SECOND};

    #[test]
    fn a_source_claiming_an_absurd_duration_does_not_size_the_peak_buffer() {
        // a color matte has no audio, so the read stops at once; the duration is what must not allocate
        let src = GeneratorSource::new(Generator::ColorMatte { color: [0.0; 4] }, 16, 16, FrameRate::FPS_24, Tick(i64::MAX / 8));
        assert!(source_peaks(&src, 0, Tick(i64::MAX / 8)).0.len() <= MAX_PEAKS);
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
        let (first, whole) = source_peaks(&src, 0, Tick(TICKS_PER_SECOND));
        assert!(whole);
        let (second, _) = source_peaks(&src, 1, Tick(TICKS_PER_SECOND));
        assert!(!first.is_empty() && first.len() == second.len());
        assert_eq!(first_peaks(&src, 0, Tick(TICKS_PER_SECOND), 4), (first[..4].to_vec(), false), "a sound over the limit is not read whole");
        assert!(first.iter().all(|&(_, hi)| (hi - 0.1).abs() < 1e-6), "stream 0 is the quiet one");
        assert!(second.iter().all(|&(_, hi)| (hi - 0.5).abs() < 1e-6), "stream 1 is its own audio, not stream 0 again");
        assert_eq!(source_peaks(&src, 2, Tick(TICKS_PER_SECOND)), (Vec::new(), false), "a missing stream has no peaks, and was not read whole");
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

    /// One waveform stands for every channel: a sound on the right alone shows, and channels in opposite phase do not
    /// cancel to a flat line.
    #[test]
    fn a_waveform_averages_the_peaks_of_every_channel() {
        for (channels, level) in [([0.0, 0.8], 0.4), ([0.6, -0.6], 0.3), ([0.5, 0.5], 0.5)] {
            let src = Stereo(TwoStreams(one_second("stereo.wav")), channels);
            let (peaks, _) = source_peaks(&src, 0, Tick(TICKS_PER_SECOND));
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

    /// The decibel scale keeps the side of the middle a level is on.
    /// A waveform is as high as its sound is loud: two recordings 20 dB apart look it, and the boost of quiet ones is
    /// a choice that never lowers a loud one.
    #[test]
    fn a_waveform_shows_the_level_that_is_heard() {
        let height = |peak: f32, clip_db: f64, boost: bool| peak * waveform_display_gain(peak, clip_db, boost);
        for peak in [1.0, 0.5, 0.1, 0.003] {
            assert!((height(peak, 0.0, false) - peak).abs() < 1e-6, "{peak} shows as {}", height(peak, 0.0, false));
        }
        assert!((height(0.5, -6.020_6, false) - 0.25).abs() < 1e-4, "the clip's gain counts");
        assert!((height(0.5, 0.0, true) - 1.0).abs() < 1e-6 && (height(0.1, 0.0, true) - 0.398_107).abs() < 1e-5);
        assert!((height(1.4, 0.0, true) - 1.4).abs() < 1e-6);
    }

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
        };
        let peaks = |reuse: bool, level: f32, whole: bool| {
            let mut decoded = false;
            let list = cached_peaks(Some(&request), reuse, &filmcraft_engine::FsServices, || {
                decoded = true;
                (vec![(-level, level)], whole)
            });
            (list, decoded)
        };
        assert_eq!(peaks(true, 0.1, false), (vec![(-0.1, 0.1)], true), "nothing is cached yet");
        assert_eq!(peaks(true, 0.2, true), (vec![(-0.2, 0.2)], true), "the read that broke off was not kept");
        assert_eq!(peaks(true, 0.3, true), (vec![(-0.2, 0.2)], false), "the cached peaks, without decoding");
        assert_eq!(peaks(false, 0.4, true), (vec![(-0.4, 0.4)], true), "Generate Audio Waveform reads the sound again");
        assert_eq!(peaks(true, 0.5, true), (vec![(-0.4, 0.4)], false), "and puts what it read in the cache");
        std::fs::write(&path, b"another recording").unwrap();
        assert_eq!(peaks(true, 0.6, true), (vec![(-0.6, 0.6)], true), "the file changed");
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
        let (old, other) = ((ItemId(7), 0), (ItemId(8), 0));
        {
            let queue = cache.lane.ready(&ctx).expect("a queue on the context's host");
            for key in [old, other] {
                queue.submit(key, Priority::VISIBLE, |_| Some(Made { list: vec![(-0.5, 0.5)], from: None, generation: 0 }));
            }
        }
        cache.forget(old.0);
        let PeakCache { shown, made_from, lane, .. } = &mut cache;
        if let Some(queue) = lane.existing() {
            while let Some(done) = queue.try_recv() {
                take(shown, made_from, done.key, done.result);
            }
        }
        assert!(cache.get(old).is_none(), "the forgotten item's finished result is gone");
        assert!(cache.get(other).is_some(), "another item's result is kept");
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
}
