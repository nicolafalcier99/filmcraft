//! The samples themselves, for a waveform zoomed in until a column covers fewer of them than one peak holds.
//!
//! The samples are read a block at a time in the background, only where a clip is on screen, and the blocks looked at
//! least recently are dropped over [`BUDGET`]. A column whose block is not read yet is drawn from the peaks.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::Mutex;

use craft::host::queue::Priority;
use filmcraft_engine::MediaPool;
use filmcraft_project::ClipId;
use filmcraft_render::clip_sound::ClipSound;
use filmcraft_time::Tick;

use super::effect_waves::Shown;
use super::waveforms::{Lane, LinkRetry, ListKey, Repaint};
use super::{FilmcraftApp, ItemId};

/// The samples show once a column covers less than this many seconds: half a peak.
pub(super) const CLOSE: f64 = 128.0 / 48_000.0;
/// Samples of a channel in one block.
const BLOCK: i64 = 32_768;
/// Samples of a channel a block is read with: its own and the next block's first.
const FRAMES: usize = BLOCK as usize + 1;
/// The most bytes of samples kept, besides those the last passes showed.
const BUDGET: usize = 128 << 20;
/// Passes after which a block nothing asked for again counts as out of sight.
const STALE: u64 = 8;

/// What the samples are of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Stream {
    /// An audio stream of an item, and the channels of it that are read when not all.
    Item(ListKey),
    /// The sound of a clip of the item after its audio effects, counted from the clip's start.
    Clip(ClipId, ItemId),
}

impl Stream {
    fn item(self) -> ItemId {
        match self {
            Stream::Item(((item, _), _)) | Stream::Clip(_, item) => item,
        }
    }
}

/// A block of samples: what it is of, the content of that sound (a nested sequence's or a clip's key, a file's
/// generation), and the block's index.
type BlockKey = (Stream, u64, i64);

/// The channels of one block, each with the next block's first sample at its end, so a line runs on between blocks. No
/// channels when the read failed.
type Block = Vec<Vec<f32>>;

#[derive(Default)]
pub(super) struct SampleCache {
    shown: HashMap<BlockKey, Block>,
    /// The pass each block was last asked for in.
    asked: Mutex<HashMap<BlockKey, u64>>,
    pass: u64,
    lane: Lane<BlockKey, Block>,
    /// [`PeakCache::retry_signal`](super::waveforms::PeakCache::retry_signal) as last seen.
    signal: u64,
}

/// The samples of one audio stream, at its own rate.
#[derive(Clone, Copy)]
pub(super) struct Samples<'a> {
    cache: &'a SampleCache,
    stream: Stream,
    content: u64,
    rate: f64,
}

impl SampleCache {
    /// Takes the finished blocks, and drops those out of sight: the waiting reads, and over the budget the blocks, the
    /// longest unseen first. Once per pass before the Timeline is shown.
    pub(super) fn pump(&mut self, ctx: &egui::Context, signal: u64) {
        // the blocks that could not be read are asked for again
        if std::mem::replace(&mut self.signal, signal) != signal {
            self.shown.retain(|_, block| !block.is_empty());
        }
        self.pump_to(ctx, BUDGET);
    }

    fn pump_to(&mut self, ctx: &egui::Context, budget: usize) {
        self.pass += 1;
        let SampleCache { shown, asked, pass, lane, .. } = self;
        let Some(queue) = lane.ready(ctx) else { return };
        // without threads (wasm32) the queue runs nothing by itself: one job a pass
        #[cfg(target_arch = "wasm32")]
        queue.run_inline(1);
        let asked = asked.get_mut().unwrap_or_else(|e| e.into_inner());
        let unseen = |asked: &HashMap<BlockKey, u64>, key: &BlockKey| *pass - asked.get(key).copied().unwrap_or(0);
        queue.reprioritize(|key, priority| (unseen(asked, key) <= STALE).then_some(priority));
        while let Some(done) = queue.try_recv() {
            shown.insert(done.key, done.result);
        }
        let mut bytes: usize = shown.values().map(bytes_of).sum();
        if bytes > budget {
            let mut out: Vec<(u64, BlockKey)> = shown.keys().map(|key| (unseen(asked, key), *key)).filter(|(age, _)| *age > STALE).collect();
            out.sort_unstable_by_key(|(age, _)| std::cmp::Reverse(*age));
            for (_, key) in out {
                if bytes <= budget {
                    break;
                }
                bytes -= shown.remove(&key).as_ref().map_or(0, bytes_of);
            }
        }
        asked.retain(|key, _| shown.contains_key(key) || queue.contains(key));
    }

    #[cfg(test)]
    pub(super) fn idle(&self) -> bool {
        self.lane.idle()
    }

    /// Drops one item's samples and the reads still under way.
    pub(super) fn forget(&mut self, item: ItemId) {
        if let Some(queue) = self.lane.existing() {
            queue.reprioritize(|key, priority| (key.0.item() != item).then_some(priority));
            while let Some(done) = queue.try_recv() {
                if done.key.0.item() != item {
                    self.shown.insert(done.key, done.result);
                }
            }
        }
        self.shown.retain(|key, _| key.0.item() != item);
    }

    /// The samples of the audio stream of an item `key` names, of its picked channels alone when it names some, reading
    /// in the background those of `seconds` (media time) that are not here yet. `ctx` is what a finished read wakes.
    /// `None` for an item without that stream.
    pub(super) fn request(&self, app: &FilmcraftApp, ctx: &egui::Context, key: ListKey, seconds: RangeInclusive<f64>) -> Option<Samples<'_>> {
        let ((item, stream), picked) = key;
        let project = &app.session.project;
        let sequence = project.sequence(item);
        let (stream, content, rate, duration) = match sequence {
            Some(seq) => (if seq.multicam.is_some() { stream } else { 0 }, app.tl.peaks.sequence_content(app, item), seq.settings.sample_rate, seq.duration()),
            None => {
                let media = project.resolve_media(item)?.1;
                // a file read again after it changed, or relinked, is another sound: its blocks are read again
                (stream, app.tl.peaks.source_generation(app, item), media.info.audio_streams.get(stream)?.sample_rate, media.info.duration)
            }
        };
        let samples = Samples { cache: self, stream: Stream::Item(((item, stream), picked)), content, rate: f64::from(rate.max(1)) };
        let retry = (sequence.is_some() || MediaPool::names_link(project, item)).then_some(&app.tl.peaks.retry);
        self.fetch(ctx, samples, (duration, seconds), retry, |start| -> Option<BlockJob> {
            if sequence.is_some() {
                let project = project.clone();
                // a failed read of a linked composition is heard as silence: watched, so that it is not drawn as such
                let provider = app.session.media.provider(project.clone(), app.session.services.clone()).stop_on_failed_links(Default::default());
                return Some(Box::new(move || {
                    let seq = super::waveforms::heard(project.sequence(item)?, stream);
                    let channels = filmcraft_render::audio::mix_for_waveform(&project, &seq, start, FRAMES, &provider).channels;
                    provider.link_failure().is_none().then_some(channels)
                }));
            }
            // a file not open yet is being opened for the waveform: no pass waits for it
            let src = app.session.media.is_open(project, item).then(|| app.session.source(item))??;
            Some(Box::new(move || {
                let channels = src.audio_stream(stream, start, FRAMES, rate).ok()?.channels;
                Some(match picked {
                    Some(picked) => picked.of_buffer(&channels).into_iter().map(<[f32]>::to_vec).collect(),
                    None => channels,
                })
            }))
        })?;
        Some(samples)
    }

    /// The samples of a clip's sound after its audio effects, `effects` being the wave on show of it, reading in the
    /// background those of `seconds` (from the clip's start) that are not here yet. A wave that is not of the clip as it is
    /// now has no way to read more of its sound: what is not here is drawn from its peaks until the new wave is shown.
    pub(super) fn request_clip(&self, app: &FilmcraftApp, ctx: &egui::Context, effects: Shown<'_>, seconds: RangeInclusive<f64>) -> Option<Samples<'_>> {
        let wave = effects.wave;
        let clip = wave.clip.id;
        let samples = Samples { cache: self, stream: Stream::Clip(clip, wave.clip.item), content: wave.key, rate: f64::from(wave.rate) };
        self.fetch(ctx, samples, (wave.clip.duration, seconds), Some(&app.tl.peaks.retry), |start| -> Option<BlockJob> {
            let sequence = app.session.state.active_sequence.filter(|_| effects.current)?;
            let project = app.session.project.clone();
            let provider = app.session.media.provider(project.clone(), app.session.services.clone()).stop_on_failed_links(Default::default());
            Some(Box::new(move || {
                let _ = filmcraft_media::pending::take();
                let channels = ClipSound::of(&project, sequence, clip, &provider)?.read(start, FRAMES)?;
                (provider.link_failure().is_none() && !filmcraft_media::pending::is_set()).then_some(channels)
            }))
        })?;
        Some(samples)
    }

    /// Reads in the background the blocks of `samples`, a sound `duration` long, that hold `seconds` of it and are not here
    /// yet; `read` gives the job that reads [`FRAMES`] samples from the one it is given.
    fn fetch(
        &self,
        ctx: &egui::Context,
        samples: Samples<'_>,
        (duration, seconds): (Tick, RangeInclusive<f64>),
        retry: Option<&LinkRetry>,
        read: impl Fn(i64) -> Option<BlockJob>,
    ) -> Option<()> {
        let queue = self.lane.existing()?;
        let block_of = |s: f64| (s * samples.rate) as i64 / BLOCK;
        let last = block_of(duration.seconds());
        for index in block_of(seconds.start().max(0.0))..=block_of(seconds.end().max(0.0)).min(last) {
            let key = (samples.stream, samples.content, index);
            self.asked.lock().unwrap_or_else(|e| e.into_inner()).insert(key, self.pass);
            if let Some(block) = self.shown.get(&key) {
                if let Some(retry) = retry.filter(|_| block.is_empty()) {
                    retry.want();
                }
                continue;
            }
            if queue.contains(&key) {
                continue;
            }
            if let Some(job) = read(index * BLOCK) {
                let wake = Repaint::of(ctx);
                queue.submit(key, Priority::VISIBLE, move |_| {
                    let _wake = wake;
                    job().unwrap_or_default()
                });
            }
        }
        Some(())
    }
}

/// Reads one block; `None` when it cannot.
type BlockJob = Box<dyn FnOnce() -> Option<Block> + Send>;

fn bytes_of(block: &Block) -> usize {
    block.iter().map(|channel| size_of_val(&channel[..])).sum()
}

impl Samples<'_> {
    /// The lowest and highest the sound goes between the media times `from` and `to` (either way round), averaged over
    /// the channels. Between two samples it runs straight from one to the other, so one column ends where the next
    /// begins. `None` while a block it needs is not read, and before or after the sound.
    pub(super) fn span(&self, from: f64, to: f64) -> Option<(f32, f32)> {
        let (from, to) = (from.min(to) * self.rate, from.max(to) * self.rate);
        if from < 0.0 {
            return None;
        }
        let blocks = (from as i64 / BLOCK)..=(to as i64 / BLOCK);
        let block = |index: i64| self.cache.shown.get(&(self.stream, self.content, index)).filter(|block| !block.is_empty());
        let channels = block(*blocks.start())?.len();
        let (mut low, mut high) = (0.0, 0.0);
        for c in 0..channels {
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for index in blocks.clone() {
                let samples = block(index)?.get(c)?;
                let head = (index * BLOCK) as f64;
                let (a, b) = ((from - head).max(0.0), (to - head).min(BLOCK as f64));
                // the line's height at both ends, and every sample between them
                let at = |p: f64| {
                    let v = *samples.get(p as usize)?;
                    Some(v + (samples.get(p as usize + 1).copied().unwrap_or(v) - v) * p.fract() as f32)
                };
                let inside = samples.get(a.ceil() as usize..=b.floor() as usize).unwrap_or_default();
                for v in inside.iter().copied().chain([at(a)?, at(b)?]) {
                    (lo, hi) = (lo.min(v), hi.max(v));
                }
            }
            (low, high) = (low + lo, high + hi);
        }
        Some((low / channels as f32, high / channels as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STREAM: Stream = Stream::Item(((ItemId(3), 0), None));

    /// A cache holding `blocks` blocks of a mono or stereo sound at 48 kHz, sample `i` of channel `c` being
    /// `sound(c, i)`.
    fn cache(channels: usize, blocks: i64, sound: impl Fn(usize, i64) -> f32) -> SampleCache {
        let mut cache = SampleCache::default();
        for b in 0..blocks {
            let block = (0..channels).map(|c| (b * BLOCK..=(b + 1) * BLOCK).map(|i| sound(c, i)).collect()).collect();
            cache.shown.insert((STREAM, 0, b), block);
        }
        cache
    }

    fn samples(cache: &SampleCache) -> Samples<'_> {
        Samples { cache, stream: STREAM, content: 0, rate: 48_000.0 }
    }

    fn near(got: Option<(f32, f32)>, want: (f32, f32)) {
        let (lo, hi) = got.expect("the samples are here");
        assert!((lo - want.0).abs() < 1e-3 && (hi - want.1).abs() < 1e-3, "{:?} and not {want:?}", (lo, hi));
    }

    const AT: f64 = 1.0 / 48_000.0;

    #[test]
    fn a_span_holds_the_lowest_and_highest_sample_in_it() {
        let cache = cache(1, 1, |_, i| match i {
            10 => 0.9,
            12 => -0.7,
            _ => 0.1,
        });
        let s = samples(&cache);
        near(s.span(8.0 * AT, 14.0 * AT), (-0.7, 0.9));
        near(s.span(14.0 * AT, 8.0 * AT), (-0.7, 0.9));
        near(s.span(20.0 * AT, 30.0 * AT), (0.1, 0.1));
    }

    /// Closer than a sample a column, the line runs straight from each sample to the next.
    #[test]
    fn a_span_narrower_than_a_sample_lies_on_the_line_between_two() {
        let cache = cache(1, 1, |_, i| if i % 2 == 0 { 0.0 } else { 0.8 });
        let s = samples(&cache);
        near(s.span(4.25 * AT, 4.5 * AT), (0.2, 0.4));
        near(s.span(5.5 * AT, 5.75 * AT), (0.2, 0.4));
    }

    #[test]
    fn a_span_runs_on_from_one_block_into_the_next() {
        let cache = cache(1, 2, |_, i| if i == BLOCK { 1.0 } else { 0.0 });
        let s = samples(&cache);
        let edge = BLOCK as f64;
        near(s.span((edge - 0.5) * AT, (edge - 0.25) * AT), (0.5, 0.75));
        near(s.span((edge - 2.0) * AT, (edge + 2.0) * AT), (0.0, 1.0));
        near(s.span((edge + 0.25) * AT, (edge + 0.5) * AT), (0.5, 0.75));
    }

    #[test]
    fn a_span_averages_the_channels() {
        let cache = cache(2, 1, |c, _| if c == 0 { 0.8 } else { -0.2 });
        near(samples(&cache).span(0.0, 10.0 * AT), (0.3, 0.3));
    }

    #[test]
    fn a_span_without_its_samples_is_left_to_the_peaks() {
        let mut cache = cache(1, 1, |_, _| 0.5);
        cache.shown.insert((STREAM, 0, 1), Vec::new());
        let s = samples(&cache);
        let edge = BLOCK as f64 * AT;
        assert_eq!(s.span(edge + 4.0 * AT, edge + 8.0 * AT), None, "a block that could not be read");
        assert_eq!(s.span(5.0 * edge, 5.0 * edge + AT), None, "a block that is not read yet");
        assert_eq!(s.span(-8.0 * AT, -4.0 * AT), None, "before the sound");
    }

    /// Over the budget the blocks longest out of sight go first; those on screen stay, however many they are.
    #[test]
    fn blocks_out_of_sight_are_dropped_over_the_budget() {
        let ctx = egui::Context::default();
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(std::sync::Arc::new(craft::host::InlineJobs))
            .install(&ctx);
        let mut cache = cache(1, 4, |_, _| 0.5);
        let one = bytes_of(&cache.shown[&(STREAM, 0, 0)]);
        for b in 0..4 {
            cache.asked.get_mut().unwrap().insert((STREAM, 0, b), [0, 1, 20, 20][b as usize]);
        }
        cache.pass = 19;
        cache.pump_to(&ctx, 3 * one);
        let mut left: Vec<i64> = cache.shown.keys().map(|key| key.2).collect();
        left.sort_unstable();
        assert_eq!(left, [1, 2, 3], "the longest unseen block goes first");
        cache.pump_to(&ctx, 0);
        let mut left: Vec<i64> = cache.shown.keys().map(|key| key.2).collect();
        left.sort_unstable();
        assert_eq!(left, [2, 3], "what is on screen stays");
    }
}
