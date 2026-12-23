//! The sound of a sequence, for a link: the same mix the exporter writes.
//!
//! [`audio`] answers `Op::Audio`: the samples `[start, start + frames)` of the sequence's Mix,
//! counted at the sample rate the client asks for, as interleaved stereo. The mix is
//! [`filmcraft_render::audio::mix_sequence`] (the mixer graph playback and export run: clip gain
//! and effects, transitions, track faders, submixes, the Mix track; a 5.1 Mix is folded to stereo
//! with the ITU-R BS.775 downmix), read from full-resolution media as an export reads it. Before
//! sample 0 and from the end of the sequence on, the answer is silence.

use std::borrow::Cow;
use std::sync::Arc;

use craft_link::{AudioData, LinkError, Stamp};
use filmcraft_engine::media_pool::{LinkWatch, PoolProvider};
use filmcraft_frame::AudioBuffer;
use filmcraft_project::{Project, Sequence};
use filmcraft_render::SourceProvider;
use filmcraft_time::Tick;

use crate::project_cache::Loaded;

/// Channels of every answer: the link carries a sequence's sound as stereo.
pub const CHANNELS: u16 = 2;
/// The longest answer, in seconds of sound: a longer request is answered with its first
/// [`MAX_SECONDS`] seconds (the answer's `frames` says how many it holds).
pub const MAX_SECONDS: u32 = 10;
/// The sample rates a request may ask for. Inside both the rates a sequence may have
/// (`SequenceSettings::validate`: up to 384 kHz) and the rates the mixer runs at unchanged
/// (1 kHz to 768 kHz), so the mix is counted at exactly the rate asked for.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
pub const MAX_SAMPLE_RATE: u32 = 384_000;

/// `frames` audio frames of the sequence `target` names (its id, or its name), from sample `start`
/// at `sample_rate`, as interleaved stereo. At most [`MAX_SECONDS`] seconds are answered.
pub fn audio(loaded: &mut Loaded, target: &str, start: i64, frames: u32, sample_rate: u32) -> Result<AudioData, LinkError> {
    let session = &loaded.session;
    let id = crate::targets::resolve(session, target)?;
    let project: &Project = &session.project;
    let seq =
        project.sequence(id).ok_or_else(|| LinkError::Remote(format!("the FilmCraft project has no sequence \"{target}\" (it may have been deleted)")))?;
    // full-resolution media, never proxies: what an export of the sequence reads
    let sources = session.media.full_res_provider(session.project.clone(), session.services.clone());
    // kept from one request to the next, so the effects of a linked clip go on across them
    std::thread_local! {
        static LINKS: Arc<LinkWatch> = Arc::default();
    }
    mix_watched(project, seq, sources, LINKS.with(Arc::clone), loaded.stamp, Span { start, frames, sample_rate })
}

/// [`mix_range`] from the pool, failing when a linked composition could not be read: the mixer
/// leaves it silent, and the other application would keep that sound as right.
fn mix_watched(project: &Project, seq: &Sequence, sources: PoolProvider, links: Arc<LinkWatch>, stamp: Stamp, span: Span) -> Result<AudioData, LinkError> {
    links.restart();
    let sources = sources.watch_links(links);
    let mixed = mix_range(project, seq, &sources, stamp, span);
    match sources.link_failure() {
        Some(why) => Err(LinkError::Remote(format!("FilmCraft: {why}"))),
        None => mixed,
    }
}

/// The samples a request asks for: `frames` of them from sample `start`, counted at `sample_rate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: i64,
    pub frames: u32,
    pub sample_rate: u32,
}

/// [`audio`] over the parts it needs: the mix of `seq` (a sequence of `project`) for `span`, read
/// from `sources`, stamped with `stamp`. A rate outside [`MIN_SAMPLE_RATE`]..=[`MAX_SAMPLE_RATE`]
/// is refused; a span longer than [`MAX_SECONDS`] is cut to that.
pub fn mix_range(project: &Project, seq: &Sequence, sources: &dyn SourceProvider, stamp: Stamp, span: Span) -> Result<AudioData, LinkError> {
    let Span { start, frames, sample_rate } = span;
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(LinkError::Remote(format!(
            "FilmCraft cannot mix audio at {sample_rate} Hz (the sample rate must be between {MIN_SAMPLE_RATE} and {MAX_SAMPLE_RATE} Hz)"
        )));
    }
    let n = capped_frames(frames, sample_rate);
    let mut samples = vec![0.0f32; n * usize::from(CHANNELS)];
    // where the sequence ends at this rate, as an export of the whole sequence counts it (its
    // last video or audio item: `targets::frame_count` ends the picture at the same place)
    let end = seq.export_end(Tick::ZERO).to_units_floor(i64::from(sample_rate));
    if let Some(part) = audible(start, n, end) {
        // The mixer counts samples at the sequence's own rate: at another rate it mixes a copy of
        // the sequence set to that rate, as the exporter does for its output rate.
        let seq = if seq.settings.sample_rate == sample_rate {
            Cow::Borrowed(seq)
        } else {
            let mut at_rate = seq.clone();
            at_rate.settings.sample_rate = sample_rate;
            Cow::Owned(at_rate)
        };
        // One second at a time, as the exporter pulls it: the mixer keeps its state from one block
        // to the next that starts where it ended, and no block is larger than a second of sound.
        let block = sample_rate as usize;
        let mut done = 0usize;
        while done < part.count {
            let len = (part.count - done).min(block);
            let mixed = guarded(|| filmcraft_render::audio::mix_sequence(project, &seq, part.first + done as i64, len, sources))?;
            interleave_into(&mut samples, part.lead + done, len, &mixed);
            done += len;
        }
    }
    Ok(AudioData { stamp, sample_rate, channels: CHANNELS, frames: n as u32, samples })
}

/// Run the mixer. A panic inside it (a project file can hold what the mixer never met) becomes the
/// error of this request instead of the end of the helper, which serves the pictures too; the
/// renderer is run the same way (`frame.rs`). The mixer's own locks survive a panic (it takes them
/// back from a poisoned state), and the DSP state that was in use is built again at the next request.
fn guarded<T>(mix: impl FnOnce() -> T) -> Result<T, LinkError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(mix))
        .map_err(|_| LinkError::Remote("FilmCraft: could not mix the audio: the mixer failed on it".to_owned()))
}

/// How many frames a request for `frames` at `sample_rate` is answered with.
fn capped_frames(frames: u32, sample_rate: u32) -> usize {
    frames.min(sample_rate.saturating_mul(MAX_SECONDS)) as usize
}

/// The part of a request that lies inside the sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Audible {
    /// Frames of silence before it in the answer.
    lead: usize,
    /// Its first sample in the sequence.
    first: i64,
    /// How many samples it is.
    count: usize,
}

/// The part of the request `[start, start + n)` inside the sequence `[0, end)`; `None` when the
/// request is all outside it.
fn audible(start: i64, n: usize, end: i64) -> Option<Audible> {
    let first = start.max(0);
    let last = start.saturating_add(n as i64).min(end);
    if last <= first {
        return None;
    }
    // `start <= first < last <= start + n`: neither difference is above `n`
    Some(Audible { lead: (first - start) as usize, first, count: (last - first) as usize })
}

/// Write the first `len` frames of the first two channels of `mixed` into the interleaved stereo
/// `out`, from frame `at` on. What `mixed` does not hold stays as it is (silence), and so does a
/// sample that is not a number (an effect that ran away must not reach the other application).
fn interleave_into(out: &mut [f32], at: usize, len: usize, mixed: &AudioBuffer) {
    let width = usize::from(CHANNELS);
    for (c, channel) in mixed.channels.iter().take(width).enumerate() {
        for (i, sample) in channel.iter().take(len).enumerate() {
            if let Some(slot) = out.get_mut((at + i) * width + c)
                && sample.is_finite()
            {
                *slot = *sample;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use filmcraft_media::generators::GeneratorSource;
    use filmcraft_media::{Generator, MediaSource};
    use filmcraft_project::{ItemId, ItemKind, Label, MediaClip, MediaRef, SequenceSettings, TrackKind};
    use filmcraft_render::SourceMap;
    use filmcraft_time::{FrameRate, TICKS_PER_SECOND, TimeRange};

    use super::*;

    /// A sequence whose one audio clip is the first two seconds of Bars and Tone, at its start.
    fn two_seconds_of_tone() -> (Project, ItemId, SourceMap) {
        let mut p = Project::new("a");
        let g = GeneratorSource::new(Generator::BarsAndTone, 64, 36, FrameRate::FPS_24, Tick(5 * TICKS_PER_SECOND));
        let info = g.info().clone();
        let id = p.add_item(
            "bars",
            Label::Iris,
            ItemKind::Media(Box::new(MediaClip {
                media: MediaRef::Generator(Generator::BarsAndTone),
                info,
                interpret: Default::default(),
                mark_in: None,
                mark_out: None,
                markers: vec![],
                offline: false,
                proxy: None,
                proxy_made_from: None,
                identity: None,
                last_read: None,
            })),
            None,
        );
        let mut map = SourceMap::default();
        map.0.insert(id, Arc::new(g));
        let seq = p.new_sequence("s", SequenceSettings::default(), 1, 1, None);
        let two_seconds = TimeRange::new(Tick::ZERO, Tick(2 * TICKS_PER_SECOND));
        let ti = p.make_track_item(id, TrackKind::Audio, Tick::ZERO, two_seconds, FrameRate::FPS_23_976).unwrap();
        p.sequence_mut(seq).unwrap().audio_tracks[0].items.push(ti);
        (p, seq, map)
    }

    /// The sequence's own sample rate, and where it ends counted at `rate`.
    fn rate_and_end(p: &Project, seq: ItemId, rate_of: impl Fn(u32) -> u32) -> (u32, u32) {
        let q = p.sequence(seq).unwrap();
        let rate = rate_of(q.settings.sample_rate);
        (rate, q.export_end(Tick::ZERO).to_units_floor(i64::from(rate)) as u32)
    }

    fn mix(p: &Project, seq: ItemId, map: &SourceMap, start: i64, frames: u32, sample_rate: u32) -> Result<AudioData, LinkError> {
        mix_range(p, p.sequence(seq).unwrap(), map, Stamp { size: 7, mtime_ns: 9 }, Span { start, frames, sample_rate })
    }

    fn loudest(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |peak, s| peak.max(s.abs()))
    }

    #[test]
    fn sound_inside_the_sequence_and_silence_before_and_after_it() {
        let (p, seq, map) = two_seconds_of_tone();
        let (own, end) = rate_and_end(&p, seq, |own| own);
        assert!(end > own, "the sequence is longer than one block of the mix");
        // a tenth of a second before the sequence, all of it, a tenth of a second after it
        let tenth = own / 10;
        let a = mix(&p, seq, &map, -i64::from(tenth), end + 2 * tenth, own).unwrap();
        assert_eq!((a.sample_rate, a.channels, a.frames), (own, CHANNELS, end + 2 * tenth));
        assert_eq!(a.samples.len(), a.frames as usize * usize::from(a.channels));
        assert_eq!(a.stamp, Stamp { size: 7, mtime_ns: 9 });
        let (before, rest) = a.samples.split_at(tenth as usize * 2);
        let (inside, after) = rest.split_at(end as usize * 2);
        assert_eq!(loudest(before), 0.0, "before sample 0");
        assert_eq!(loudest(after), 0.0, "past the end");
        // the tone plays in every tenth of a second of the sequence, in both channels
        for (i, piece) in inside.chunks_exact(tenth as usize * 2).enumerate() {
            let left = piece.iter().step_by(2).fold(0.0f32, |peak, s| peak.max(s.abs()));
            let right = piece.iter().skip(1).step_by(2).fold(0.0f32, |peak, s| peak.max(s.abs()));
            assert!(left > 0.01 && right > 0.01, "tenth {i} of the sequence: left {left}, right {right}");
        }
        // a request wholly outside is silence of the length asked for
        let past = mix(&p, seq, &map, i64::from(end) * 3, tenth, own).unwrap();
        assert_eq!((past.frames, loudest(&past.samples)), (tenth, 0.0));
        let early = mix(&p, seq, &map, i64::MIN, tenth, own).unwrap();
        assert_eq!((early.frames, loudest(&early.samples)), (tenth, 0.0));
        let late = mix(&p, seq, &map, i64::MAX, tenth, own).unwrap();
        assert_eq!((late.frames, loudest(&late.samples)), (tenth, 0.0));
    }

    #[test]
    fn another_sample_rate_covers_the_same_time() {
        let (p, seq, map) = two_seconds_of_tone();
        let (own, _) = rate_and_end(&p, seq, |own| own);
        let (half, end) = rate_and_end(&p, seq, |own| own / 2);
        // the whole sequence and half a second more, at half the sequence's rate
        let a = mix(&p, seq, &map, 0, end + half / 2, half).unwrap();
        assert_eq!((a.sample_rate, a.frames), (half, end + half / 2));
        let (inside, after) = a.samples.split_at(end as usize * 2);
        let last_tenth = &inside[inside.len() - (half as usize / 10) * 2..];
        assert!(loudest(last_tenth) > 0.01, "the tone plays to the end of the sequence");
        assert_eq!(loudest(after), 0.0, "past the end");
        // the sequence itself keeps its rate
        assert_eq!(p.sequence(seq).unwrap().settings.sample_rate, own);
    }

    #[test]
    fn requests_in_pieces_give_the_samples_of_one_request() {
        let (p, seq, map) = two_seconds_of_tone();
        let (own, end) = rate_and_end(&p, seq, |own| own);
        let whole = mix(&p, seq, &map, 0, end, own).unwrap();
        let cut = own / 3;
        let head = mix(&p, seq, &map, 0, cut, own).unwrap();
        let tail = mix(&p, seq, &map, i64::from(cut), end - cut, own).unwrap();
        let joined: Vec<f32> = head.samples.iter().chain(&tail.samples).copied().collect();
        assert_eq!(joined.len(), whole.samples.len());
        let apart = joined.iter().zip(&whole.samples).fold(0.0f32, |worst, (a, b)| worst.max((a - b).abs()));
        assert!(apart < 1e-4, "pieces differ from the whole by {apart}");
    }

    #[test]
    fn a_long_request_is_cut_and_a_rate_the_mixer_cannot_run_is_refused() {
        let (p, seq, map) = two_seconds_of_tone();
        let (own, end) = rate_and_end(&p, seq, |own| own);
        let long = mix(&p, seq, &map, 0, u32::MAX, own).unwrap();
        assert!(long.frames < u32::MAX && long.frames >= end, "cut to {} frames", long.frames);
        assert_eq!(long.samples.len(), long.frames as usize * usize::from(long.channels));
        assert!(mix(&p, seq, &map, 0, 16, 0).is_err());
        assert!(mix(&p, seq, &map, 0, 16, u32::MAX).is_err());
        assert_eq!(mix(&p, seq, &map, 0, 0, own).unwrap().samples.len(), 0);
    }

    #[test]
    fn the_audible_part_of_a_request() {
        assert_eq!(audible(-10, 30, 100), Some(Audible { lead: 10, first: 0, count: 20 }));
        assert_eq!(audible(90, 30, 100), Some(Audible { lead: 0, first: 90, count: 10 }));
        assert_eq!(audible(100, 30, 100), None);
        assert_eq!(audible(-30, 30, 100), None);
        assert_eq!(audible(i64::MAX - 5, 30, i64::MAX), Some(Audible { lead: 0, first: i64::MAX - 5, count: 5 }));
        assert_eq!(audible(0, 30, 0), None);
    }

    /// A linked composition that no longer answers.
    struct Gone(filmcraft_media::MediaInfo);

    impl MediaSource for Gone {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.0
        }
        fn video_frame(&self, _: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::Offline("the application is gone".into()))
        }
        fn audio(&self, _: i64, _: usize, _: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            Err(filmcraft_media::MediaError::Offline("the application is gone".into()))
        }
    }

    /// `p` with item `id` a linked composition that no longer answers, and the pool's provider.
    fn gone(mut p: Project, id: ItemId) -> (Arc<Project>, filmcraft_engine::media_pool::PoolProvider) {
        let media = p.item_mut(id).unwrap().as_media_mut().unwrap();
        media.media = MediaRef::File { path: "/nowhere/intro.craftlink".into() };
        let pool = Arc::new(filmcraft_engine::media_pool::MediaPool::default());
        pool.insert(id, Arc::new(Gone(media.info.clone())));
        let p = Arc::new(p);
        let sources = pool.full_res_provider(p.clone(), Arc::new(filmcraft_engine::FsServices));
        (p, sources)
    }

    #[test]
    fn sound_without_its_linked_composition_is_an_error() {
        let (p, seq, _) = two_seconds_of_tone();
        let id = p.sequence(seq).unwrap().audio_tracks[0].items[0].item;
        let (p, sources) = gone(p, id);
        let span = Span { start: 0, frames: 4_800, sample_rate: 48_000 };
        let e = mix_watched(&p, p.sequence(seq).unwrap(), sources, Default::default(), Stamp { size: 7, mtime_ns: 9 }, span).unwrap_err();
        assert!(e.to_string().contains("linked composition bars"), "{e}");
    }
}
