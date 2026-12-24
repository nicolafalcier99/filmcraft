//! The sound of one clip after its speed, reverse, audio effects, Channel Volume and Panner, for its waveform.
//!
//! It is what the mixer plays of the clip before clip gain, Volume, Essential Sound ▸ Mute, transitions and the track: the
//! same reads, effects, pre-roll and latency compensation ([`crate::audio`], [`crate::audio_fx`]). Clip gain and Volume
//! are one gain for every channel, applied after every effect wherever Volume stands in the rack, so a painter multiplies
//! them in and a change of Volume needs no new sound. Channel Volume and the Panner treat each channel on its own, which
//! one shape for all channels cannot take back, so they are in the samples.
//!
//! A reader keeps the chain of the clip's own effects to itself, so drawing a waveform neither takes nor pushes out the
//! chain a playing clip goes on with. The clips inside a nested sequence are mixed as the mixer does it, through the
//! chains all readers share: reading a nest while it plays can make the effects in it settle again.

use filmcraft_audio_dsp::channels as chans;
use filmcraft_project::{ClipId, ItemId, Project, TrackItem};

use crate::SourceProvider;
use crate::audio::{self, OwnReader, Window};

/// The most samples of its source one step reads: a clip played fast reads many for each of its own.
const STEP: f64 = 48_000.0;

/// Reads the sound of one clip after its effects, in samples of its sequence counted from the clip's start.
pub struct ClipSound<'a> {
    project: &'a Project,
    item: &'a TrackItem,
    sources: &'a dyn SourceProvider,
    rate: u32,
    width: usize,
    /// The channels the clip's own sound is on.
    carriers: Vec<usize>,
    own: OwnReader,
}

impl<'a> ClipSound<'a> {
    /// The sound of clip `clip` of sequence `sequence`, which gives the sample rate and, by the clip's track, the number
    /// of channels its effects run on. `None` for a clip that is not there or has no sound.
    pub fn of(project: &'a Project, sequence: ItemId, clip: ClipId, sources: &'a dyn SourceProvider) -> Option<Self> {
        let (_, item) = project.sequence(sequence)?.find_item(clip)?;
        Self::of_item(project, sequence, item, sources)
    }

    /// [`of`](Self::of) for `item` in place of the clip of its id: the same clip as it would be after a change that is
    /// not made yet, such as a trim.
    pub fn of_item(project: &'a Project, sequence: ItemId, item: &'a TrackItem, sources: &'a dyn SourceProvider) -> Option<Self> {
        let seq = project.sequence(sequence)?;
        let (track, _) = seq.find_item(item.id)?;
        let width = crate::mixer::width_of(seq.track(track)?.channels);
        let available = match project.sequence(item.item) {
            Some(nested) => audio::master_layout(nested).channels(),
            None => sources.source(item.item)?.info().audio_streams.get(item.audio_stream)?.channels as usize,
        };
        let carriers = match (width, audio::source_51(item, available).len()) {
            (6, 1) => vec![chans::C],
            (6, 2) => vec![chans::L, chans::R],
            _ => (0..width).collect(),
        };
        Some(ClipSound { project, item, sources, rate: audio::bounded_sample_rate(seq.settings.sample_rate), width, carriers, own: OwnReader::default() })
    }

    /// Samples a second.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// The timeline samples the clip starts and ends at.
    fn span(&self) -> (i64, i64) {
        let at = |t: filmcraft_time::Tick| t.to_units_floor(i64::from(self.rate));
        (at(self.item.start), at(self.item.end()))
    }

    /// How many samples the clip lasts.
    pub fn len(&self) -> i64 {
        let (first, end) = self.span();
        (end - first).max(0)
    }

    /// Whether the clip lasts no sample.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `frames` samples from sample `start` of the clip, of each channel the clip's own sound is on (on a 5.1 track a
    /// mono clip is on the centre alone); silent before the clip and past its end. A read that starts where the last one
    /// ended goes on with the clip's running effects, any other lets them settle first, as playback started there does.
    /// `None` when the clip has no sound to read, or its own media could not be read: the silence in its place is not the
    /// clip's sound. (Media that fails inside a nested sequence is silent here, as the mixer plays it.)
    pub fn read(&mut self, start: i64, frames: usize) -> Option<Vec<Vec<f32>>> {
        let mut out = vec![vec![0.0f32; frames]; self.carriers.len()];
        let first = self.span().0;
        let end = start.saturating_add(frames as i64).min(self.len());
        let step = ((STEP / audio::read_speed(self.item)) as i64).max(256);
        let mut at = start.max(0);
        while at < end {
            let n = step.min(end - at);
            let win = Window { start: first + at, frames: n as usize, sr: self.rate };
            let read = audio::effected_clip(self.project, self.item, win, self.sources, self.width, &mut self.own)?;
            if self.own.failed.replace(false) {
                // the chain has run over silence
                self.own.chain = None;
                return None;
            }
            let to = (at - start) as usize;
            for (dst, src) in out.iter_mut().zip(self.carriers.iter().filter_map(|c| read.get(*c))) {
                for (d, s) in dst.iter_mut().skip(to).zip(src) {
                    *d = *s;
                }
            }
            at += n;
        }
        if audio::placing(self.item).is_some() {
            audio::place(self.item, &mut out, &self.carriers, self.width, first.saturating_add(start), self.rate);
        }
        Some(out)
    }
}

/// The effects of a clip that make its sound another one, with their settings.
fn shaping(it: &TrackItem) -> impl Iterator<Item = (&String, &std::collections::BTreeMap<String, filmcraft_project::Param>)> {
    let shapes = |e: &&filmcraft_project::EffectInstance| e.enabled && (crate::audio_fx::supported(&e.effect) || e.effect == crate::remix::EFFECT);
    it.effects.iter().filter(shapes).map(|e| (&e.effect, &e.params))
}

/// What a clip plays of its item, and how.
fn played(it: &TrackItem) -> impl PartialEq + serde::Serialize + '_ {
    let part = (it.source_in, it.duration, it.speed, it.reverse, it.maintain_pitch, it.frame_hold);
    ((it.item, it.audio_stream, &it.source_channels, &it.multicam), part)
}

/// A key that changes when the sound a [`ClipSound`] of clip `it` reads does: with its effects and their settings, its
/// Channel Volume and Panner, what it plays of its item and how, and the `rate` and `width` (channels) of the track it is
/// played at. It stays the same when the clip moves, and with its gain and Volume. A change inside the item itself (a
/// file read again, an edit in a nested sequence) is not in it.
pub fn sound_key(rate: u32, width: usize, it: &TrackItem) -> u64 {
    let mut h = crate::preview::Fnv128::new();
    h.json(&(rate, width, shaping(it).collect::<Vec<_>>()));
    h.json(&played(it));
    h.json(&audio::placing(it));
    (h.0 ^ (h.0 >> 64)) as u64
}

/// Whether two clips treat their sound alike: the same effects with the same settings, Channel Volume and Panner. What
/// each plays of its item is left out.
pub fn same_treatment(a: &TrackItem, b: &TrackItem) -> bool {
    audio::placing(a) == audio::placing(b) && shaping(a).eq(shaping(b))
}

/// Whether [`sound_key`] is the same for two clips at one rate and width, told without writing out their effects.
pub fn same_sound(a: &TrackItem, b: &TrackItem) -> bool {
    played(a) == played(b) && same_treatment(a, b)
}
