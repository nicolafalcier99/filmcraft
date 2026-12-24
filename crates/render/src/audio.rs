//! Clip-level audio: clip gain → clip effects → Volume / Channel Volume / Panner, audio transitions
//! and speed changes (varispeed resampling, or a time stretch that keeps the pitch with Maintain
//! Audio Pitch, see `stretch`), summed per track. The track/submix/Mix graph that
//! consumes it is [`crate::mixer`].
//!
//! Stereo, mono and adaptive tracks carry two channels. 5.1 tracks carry six (L, R, C, LFE, Ls,
//! Rs): their clips play the source's first six channels (or the six `source_channels` picked with
//! Modify ▸ Audio Channels); mono and stereo sources on a 5.1 track are upmixed onto the front
//! speakers ([`filmcraft_audio_dsp::channels`]). The clip Panner (stereo balance) does not apply to
//! 5.1 clips, and Channel Volume's left/right levels apply to L and R.

use std::cell::Cell;
use std::collections::HashMap;

use filmcraft_audio_dsp::channels::{self as chans, Layout, Mixdown};
use filmcraft_frame::AudioBuffer;
use filmcraft_project::{AudioChannels, EffectInstance, Project, Sequence, Track, TrackId, TrackItem};
use filmcraft_time::{TICKS_PER_SECOND, Tick, TimeRange};

use crate::audio_fx::{Chain, SAVED_STATES, SavedChains};
use crate::mixer::Override;
use crate::{SourceProvider, transitions};

/// Live Clip Mixer lanes ([`crate::mixer::LiveMix`] overrides keyed by the track id): the clip
/// Volume level (dB) and Panner balance of the clip under the playhead while a Clip Mixer control
/// is held.
pub const CLIP_LANE_VOLUME: &str = "clip.volume";
pub const CLIP_LANE_PAN: &str = "clip.pan";

pub fn db_to_gain(db: f64) -> f32 {
    if db <= -96.0 { 0.0 } else { 10f64.powf(db / 20.0) as f32 }
}

/// Mix `frames` stereo samples of sequence audio starting at sample `start` (sequence rate), through
/// the full mixer graph ([`crate::mixer`]). A 5.1 Mix is folded to stereo with the ITU-R BS.775
/// downmix. Export and playback use [`mix_sequence_layout`] for other channel counts.
pub fn mix_sequence(project: &Project, seq: &Sequence, start: i64, frames: usize, sources: &dyn SourceProvider) -> AudioBuffer {
    to_layout(crate::mixer::mix_graph(project, seq, start, frames, sources, None), Layout::Stereo, Mixdown::FrontRear)
}

/// [`mix_sequence`] for drawing a waveform. The running effects of its mixer graph (tracks, submixes and Mix) are its
/// own, so two mixes that differ in which tracks are muted (the cameras of a multi-camera source) do not go on with each
/// other's. Those of the clips inside are shared with every reader, see [`crate::clip_sound`].
pub fn mix_for_waveform(project: &Project, seq: &Sequence, start: i64, frames: usize, sources: &dyn SourceProvider) -> AudioBuffer {
    let scope = MixScope { waveform: true, ..MixScope::default() };
    to_layout(crate::mixer::mix_graph_at(project, seq, start, frames, sources, None, scope), Layout::Stereo, Mixdown::FrontRear)
}

/// The sequence mix in `layout` (mono, stereo or 5.1): a 5.1 Mix is downmixed with `mixdown`
/// (BS.775 for [`Mixdown::FrontRear`]), a stereo Mix is upmixed onto the front speakers.
pub fn mix_sequence_layout(
    project: &Project,
    seq: &Sequence,
    start: i64,
    frames: usize,
    sources: &dyn SourceProvider,
    layout: Layout,
    mixdown: Mixdown,
) -> AudioBuffer {
    to_layout(crate::mixer::mix_graph(project, seq, start, frames, sources, None), layout, mixdown)
}

/// Convert a mixed buffer (2 or 6 channels) to `layout`.
pub fn to_layout(b: AudioBuffer, layout: Layout, mixdown: Mixdown) -> AudioBuffer {
    if b.channels.len() == layout.channels() {
        return b;
    }
    AudioBuffer { sample_rate: b.sample_rate, channels: chans::convert_owned(b.channels, layout, mixdown) }
}

/// The layout of a sequence's Mix (`SequenceSettings::audio_master`; mono and adaptive Mixes play
/// as stereo).
pub fn master_layout(seq: &Sequence) -> Layout {
    if seq.settings.audio_master == AudioChannels::Surround51 { Layout::Surround51 } else { Layout::Stereo }
}

/// The summed clip audio of one track (clip gain, clip effects, Volume / Channel Volume / Panner,
/// audio transitions) for sequence samples `[start, start + frames)`: the track's mixer input
/// (2 channels, or 6 for a 5.1 track).
pub fn track_input(project: &Project, track: &Track, start: i64, frames: usize, sr: u32, sources: &dyn SourceProvider) -> AudioBuffer {
    track_input_live(project, track, start, frames, sr, sources, &HashMap::new())
}

/// [`track_input`] with the live mixer overrides: held Clip Mixer controls ([`CLIP_LANE_VOLUME`],
/// [`CLIP_LANE_PAN`] on this track) replace the clip's Volume / Panner values while held.
pub fn track_input_live(
    project: &Project,
    track: &Track,
    start: i64,
    frames: usize,
    sr: u32,
    sources: &dyn SourceProvider,
    ovs: &HashMap<(TrackId, String), Override>,
) -> AudioBuffer {
    track_input_at(project, track, Window { start, frames, sr }, sources, ovs, MixScope::default())
}

/// A run of `frames` samples starting at sample `start`, counted at `sr` samples per second.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    pub start: i64,
    pub frames: usize,
    pub sr: u32,
}

/// What a mix hands down to the clips and nested sequences it reads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MixScope {
    /// How many nested sequences deep the sequence being mixed is ([`crate::MAX_NEST_DEPTH`] ends the descent).
    pub depth: u32,
    /// How many saved effect states each clip and each graph keeps.
    pub states: usize,
    /// Read for playback or its meters ([`crate::mixer::LiveMix`]), not for a render.
    pub live: bool,
    /// Read to draw a waveform: its graph states are kept apart from those of playback and renders.
    pub waveform: bool,
}

impl Default for MixScope {
    fn default() -> Self {
        MixScope { depth: 0, states: SAVED_STATES, live: false, waveform: false }
    }
}

/// [`track_input_live`] for a track of a mix in `scope`.
pub(crate) fn track_input_at(
    project: &Project,
    track: &Track,
    win: Window,
    sources: &dyn SourceProvider,
    ovs: &HashMap<(TrackId, String), Override>,
    scope: MixScope,
) -> AudioBuffer {
    let Window { start, frames, sr } = win;
    let w = crate::mixer::width_of(track.channels);
    let live =
        ClipLive { vol: ovs.get(&(track.id, CLIP_LANE_VOLUME.to_string())).copied(), pan: ovs.get(&(track.id, CLIP_LANE_PAN.to_string())).copied(), scope };
    let range = TimeRange::from_bounds(Tick::from_units(start, sr as i64), Tick::from_units(start + frames as i64, sr as i64));
    let mut dry = AudioBuffer::silence(sr, w, frames);
    for item in track.items.iter().filter(|i| i.enabled && i.range().overlaps(&range)) {
        mix_item(project, item, item, win, sources, &mut dry, &live);
    }
    // Each transition replaces its span in track order. Keep the underlying clip mix
    // available so an overlapping fade always starts from the audio of the active piece.
    let mut transitioned = None;
    for tr in &track.transitions {
        if !tr.range().overlaps(&range) {
            continue;
        }
        let output = transitioned.get_or_insert_with(|| dry.clone());
        // A one-sided fade across multicamera edits follows what each piece actually
        // plays. Reading only the anchor's handles would play its angle over later cuts.
        if let Some(span) = track.multicam_fade_span(tr) {
            let fade_start = tr.start.to_units_floor(sr as i64);
            let duration = tr.duration.to_units_floor(sr as i64).max(1) as f32;
            let first = start.max(fade_start).max(span.start.to_units_floor(sr as i64));
            let end = (start + frames as i64).min(tr.end().to_units_floor(sr as i64)).min(span.end().to_units_floor(sr as i64));
            for sample in first..end {
                let (outgoing, incoming) = transitions::fade_gains(tr, (sample - fade_start) as f32 / duration);
                let gain = if tr.to.is_some() { incoming } else { outgoing };
                let i = (sample - start) as usize;
                for (dst, src) in output.channels.iter_mut().zip(&dry.channels) {
                    dst[i] = src[i] * gain;
                }
            }
            continue;
        }
        // Re-mix: recompute the covered samples with crossfade gains. Both sides play over the
        // whole transition, into their handles as the picture does, so a transition centred on a
        // cut overlaps the two clips instead of only fading each on its own side of the cut.
        let (from_src, to_src) = (tr.from.and_then(|id| track.item(id)), tr.to.and_then(|id| track.item(id)));
        let from = from_src.map(|i| with_handles(i, tr.start, tr.end()));
        let to = to_src.map(|i| with_handles(i, tr.start, tr.end()));
        let s0 = tr.start.to_units_floor(sr as i64).max(start);
        let s1 = tr.end().to_units_floor(sr as i64).min(start + frames as i64);
        if s1 <= s0 {
            continue;
        }
        let n = (s1 - s0) as usize;
        let off = (s0 - start) as usize;
        let mut a = AudioBuffer::silence(sr, w, n);
        let mut b = AudioBuffer::silence(sr, w, n);
        if let (Some(f), Some(orig)) = (&from, from_src) {
            mix_item(project, f, orig, Window { start: s0, frames: n, sr }, sources, &mut a, &live);
        }
        if let (Some(tt), Some(orig)) = (&to, to_src) {
            mix_item(project, tt, orig, Window { start: s0, frames: n, sr }, sources, &mut b, &live);
        }
        let dur = (tr.end() - tr.start).to_units_floor(sr as i64).max(1) as f32;
        let base = (s0 - tr.start.to_units_floor(sr as i64)) as f32;
        for i in 0..n {
            let p = (base + i as f32) / dur;
            let (ga, gb) = transitions::fade_gains(tr, p);
            for c in 0..w {
                output.channels[c][off + i] = a.channels[c][i] * ga + b.channels[c][i] * gb;
            }
        }
    }
    transitioned.unwrap_or(dry)
}

/// `item` lengthened to cover `[t0, t1)` with its media timing unchanged: the part before its in
/// point and after its out point plays the source's handles (silent where the source has none).
/// Remixed clips have no linear media to extend and stay as they are.
fn with_handles(item: &TrackItem, t0: Tick, t1: Tick) -> TrackItem {
    let mut ext = item.clone();
    if crate::remix::is_remixed(item) {
        return ext;
    }
    let head = (item.start - t0).max(Tick::ZERO);
    let tail = (t1 - item.end()).max(Tick::ZERO);
    ext.start = item.start - head;
    ext.duration = item.duration + head + tail;
    // forward media time is source_in + (t - start)·speed; reversed it counts down from the out
    // point, so the extra head (forward) or tail (reverse) moves source_in back
    let shift = if item.reverse { tail } else { head };
    // the speed the clip's audio is read at, so the handles line up with it above the speed cap
    ext.source_in = item.source_in - Tick((shift.0 as f64 * read_speed(item)).round() as i64);
    ext
}

/// Held Clip Mixer controls of one track.
#[derive(Default)]
struct ClipLive {
    vol: Option<Override>,
    pan: Option<Override>,
    scope: MixScope,
}

/// Balance for stereo signals (clip Panner, stereo track pan): centre = unity on both sides, turning
/// one way attenuates the other side along the −3 dB constant-power curve (normalised so the
/// centre is 0 dB); hard left/right silences the opposite side.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    let k = std::f32::consts::SQRT_2;
    ((a.cos() * k).min(1.0), (a.sin() * k).min(1.0))
}

/// Whether Essential Sound ▸ Mute silences the clip, whatever its effects and gains are.
pub fn muted(item: &TrackItem) -> bool {
    item.essential.as_ref().is_some_and(|e| e.mute)
}

/// The clip's Channel Volume, unless it is off or bypassed.
fn channel_volume(item: &TrackItem) -> Option<&EffectInstance> {
    item.effect("channel_volume").filter(|e| e.enabled && !e.param("bypass").and_then(|p| p.value.as_bool()).unwrap_or(false))
}

/// The clip's Panner, unless it is off.
fn panner(item: &TrackItem) -> Option<&EffectInstance> {
    item.effect("panner").filter(|e| e.enabled)
}

/// The gains of Channel Volume `effect` on the left and right channel at media time `at`.
fn channel_volume_gains(effect: Option<&EffectInstance>, at: Tick) -> (f32, f32) {
    effect.map(|e| (db_to_gain(e.f64_at("left", at)), db_to_gain(e.f64_at("right", at)))).unwrap_or((1.0, 1.0))
}

/// The settings of the clip's Channel Volume and of its Panner, each only while it is away from the middle at some time:
/// the sound's channels are then not as loud as they are after the effects. `None` while both leave them alone.
pub(crate) fn placing(item: &TrackItem) -> Option<impl PartialEq + serde::Serialize + '_> {
    let away = |e: &&EffectInstance, ids: &[&str]| ids.iter().any(|id| e.param(id).is_some_and(|p| p.is_animated() || p.value.as_f64() != Some(0.0)));
    let volume = channel_volume(item).filter(|e| away(e, &["left", "right"])).map(|e| &e.params);
    let pan = panner(item).filter(|e| away(e, &["balance"])).map(|e| &e.params);
    (volume.is_some() || pan.is_some()).then_some((volume, pan))
}

/// Puts the clip's Channel Volume and Panner on `channels`, the channels `carriers` of its sound on a track `w` wide from
/// timeline sample `from` at rate `sr`, as [`mix_item`] puts them on what it plays.
pub(crate) fn place(item: &TrackItem, channels: &mut [Vec<f32>], carriers: &[usize], w: usize, from: i64, sr: u32) {
    let (volume, pan) = (channel_volume(item), panner(item));
    let frames = channels.first().map_or(0, Vec::len);
    let mut at = 0;
    while at < frames {
        // on the grid of 64 samples the mixer changes its gains on
        let block = from.saturating_add(at as i64).div_euclid(64);
        let end = usize::try_from((block + 1) * 64 - from).unwrap_or(frames).min(frames);
        let mt = item.source_time_at(Tick::from_units(block * 64, i64::from(sr)));
        let (cl, cr) = channel_volume_gains(volume, mt);
        let (pl, pr) = pan.map_or((1.0, 1.0), |e| pan_gains((e.f64_at("balance", mt) / 100.0) as f32));
        for (samples, carrier) in channels.iter_mut().zip(carriers) {
            let gain = match (w, *carrier) {
                (2, 0) => cl * pl,
                (2, _) => cr * pr,
                (_, chans::L) => cl,
                (_, chans::R) => cr,
                _ => 1.0,
            };
            samples.iter_mut().take(end).skip(at).for_each(|v| *v *= gain);
        }
        at = end.max(at + 1);
    }
}

/// `timing` is the clip as stored: keyframed volume and pan are evaluated on its media time, not on
/// `item`'s, whose `source_in` a transition's handles have shifted.
fn mix_item(project: &Project, item: &TrackItem, timing: &TrackItem, win: Window, sources: &dyn SourceProvider, out: &mut AudioBuffer, live: &ClipLive) {
    let Window { start, frames, sr } = win;
    let item_s0 = item.start.to_units_floor(sr as i64);
    let item_s1 = item.end().to_units_floor(sr as i64);
    let a0 = start.max(item_s0);
    let a1 = (start + frames as i64).min(item_s1);
    if a1 <= a0 {
        return;
    }
    if muted(item) {
        return;
    }
    let w = out.channels.len();
    let n = (a1 - a0) as usize;
    let Some(buf) = effected_in(project, item, Window { start: a0, frames: n, sr }, sources, w, live.scope, None) else { return };
    // gains: clip gain × Volume (keyframed, per 64-sample block) × channel volume × panner
    let clip_gain = db_to_gain(item.gain_db);
    let vol = item.effect("volume").filter(|e| e.enabled && !e.param("bypass").and_then(|p| p.value.as_bool()).unwrap_or(false));
    let chv = channel_volume(item);
    let pan = panner(item);
    let off = (a0 - start) as usize;
    // Gains change on an absolute 64-sample grid, so the output does not depend on how callers cut
    // the timeline into requests.
    let mut blk = 0usize;
    while blk < n {
        let t_tl = Tick::from_units((a0 + blk as i64).div_euclid(64) * 64, sr as i64);
        let mt = timing.source_time_at(t_tl);
        let level = |auto: f64| live.vol.map(|o| o.at(t_tl, auto)).unwrap_or(auto);
        let v = match vol {
            Some(e) => db_to_gain(level(e.f64_at("level", mt))),
            None if live.vol.is_some() => db_to_gain(level(0.0)),
            None => 1.0,
        };
        let (cl, cr) = channel_volume_gains(chv, mt);
        let balance = |auto: f64| live.pan.map(|o| o.at(t_tl, auto)).unwrap_or(auto);
        let (pl, pr) = match pan {
            Some(e) => pan_gains((balance(e.f64_at("balance", mt)) / 100.0) as f32),
            None if live.pan.is_some() => pan_gains((balance(0.0) / 100.0) as f32),
            None => (1.0, 1.0),
        };
        let g = clip_gain * v;
        let end = (((a0 + blk as i64).div_euclid(64) + 1) * 64 - a0).min(n as i64) as usize;
        if w == 2 {
            for i in blk..end {
                let (l, r) = (buf[0][i], buf[1][i]);
                out.channels[0][off + i] += l * g * cl * pl;
                out.channels[1][off + i] += r * g * cr * pr;
            }
        } else {
            for (c, (dst, src)) in out.channels.iter_mut().zip(&buf).enumerate() {
                let gc = g * match c {
                    chans::L => cl,
                    chans::R => cr,
                    _ => 1.0,
                };
                for i in blk..end {
                    dst[off + i] += src[i] * gc;
                }
            }
        }
        blk = end;
    }
}

/// The sound of `item` after speed/reverse and clip effects, before clip gain, Volume and Panner, for the timeline samples
/// of `win` (inside the clip) as `w` channels, for a waveform. `None` when the clip has no sound. `own` keeps this
/// reader's effect chain, and notes a read of the clip's own media that failed.
pub(crate) fn effected_clip(
    project: &Project,
    item: &TrackItem,
    win: Window,
    sources: &dyn SourceProvider,
    w: usize,
    own: &mut OwnReader,
) -> Option<Vec<Vec<f32>>> {
    effected_in(project, item, win, sources, w, MixScope { waveform: true, ..MixScope::default() }, Some(own))
}

/// What a reader of one clip keeps to itself.
#[derive(Default)]
pub(crate) struct OwnReader {
    pub chain: Option<Chain>,
    /// A read of the clip's media failed: what was made of it has silence in its place.
    pub failed: Cell<bool>,
}

/// [`effected_clip`] for a clip read by a mix in `scope`.
fn effected_in(
    project: &Project,
    item: &TrackItem,
    win: Window,
    sources: &dyn SourceProvider,
    w: usize,
    scope: MixScope,
    own: Option<&mut OwnReader>,
) -> Option<Vec<Vec<f32>>> {
    let sr = win.sr;
    let (own, failed) = match own {
        Some(OwnReader { chain, failed }) => (Some(chain), Some(&*failed)),
        None => (None, None),
    };
    if let Some(nested) = project.sequence(item.item) {
        // Past the depth limit a nest is silent, like its picture is empty, so a sequence that
        // contains itself (a damaged project; the editor refuses to make one) cannot recurse
        // without end.
        if scope.depth >= crate::MAX_NEST_DEPTH {
            return None;
        }
        // A multi-camera clip plays the audio of its source's audio setting: camera 1, all
        // cameras, or (when switching audio) the angle the clip selects.
        let q = if nested.multicam.is_some() {
            std::borrow::Cow::Owned(nested.with_angle_audio(item.multicam_angle(nested)))
        } else {
            std::borrow::Cow::Borrowed(nested)
        };
        // The nested sequence is the clip's source: speed, reverse and clip effects apply to its
        // mix exactly as they do to a media clip's sound.
        let read = |m0: i64, len: usize| Some(nested_mix(project, &q, Window { start: m0, frames: len, sr }, sources, w, scope));
        return Some(effected(item, &read, win, w, SavedChains { source: None, states: scope.states }, own));
    }
    let src = sources.source(item.item)?;
    if !src.info().has_audio() {
        return None;
    }
    let saved = SavedChains { source: Some(&src), states: scope.states };
    let read = |m0: i64, len: usize| {
        let read = src.audio_stream(item.audio_stream, m0, len, sr);
        if let (Err(_), Some(failed)) = (&read, failed) {
            failed.set(true);
        }
        read.ok()
    };
    Some(effected(item, &read, win, w, saved, own))
}

/// `len` samples of a nested sequence's mix starting at sample `m0` of its own time, counted at
/// `sr` (the rate of the sequence the nest is in), as `w` channels. The nested sequence is mixed at
/// its own sample rate and converted when the two differ; time before its start is silent.
/// `scope` is the one of the sequence the nest is in.
fn nested_mix(project: &Project, nested: &Sequence, win: Window, sources: &dyn SourceProvider, w: usize, scope: MixScope) -> AudioBuffer {
    let Window { start: m0, frames: len, sr } = win;
    // a damaged project can claim any rate: keep the buffer below sized by a real one
    let own = bounded_sample_rate(nested.settings.sample_rate);
    let sr = sr.max(1);
    // the nested sequence's samples that cover [m0, m0 + len) at `sr`
    let at = |i: i64| i as f64 * own as f64 / sr as f64;
    let first = if own == sr { m0 } else { at(m0).floor() as i64 };
    let count = if own == sr { len } else { (at(m0.saturating_add(len as i64)).ceil() as i64).saturating_sub(first).max(0) as usize + 2 };
    // nothing plays before the sequence starts
    let lead = first.min(0).unsigned_abs().min(count as u64) as usize;
    let mut mix = AudioBuffer::silence(own, w, count);
    if count > lead {
        let b = crate::mixer::mix_graph_at(project, nested, first + lead as i64, count - lead, sources, None, MixScope { depth: scope.depth + 1, ..scope });
        let b = to_layout(b, Layout::from_channels(w), Mixdown::FrontRear);
        for (dst, src) in mix.channels.iter_mut().zip(&b.channels) {
            let m = src.len().min(count - lead);
            dst[lead..lead + m].copy_from_slice(&src[..m]);
        }
    }
    if own == sr {
        mix.sample_rate = sr;
        return mix;
    }
    let mut out = AudioBuffer::silence(sr, w, len);
    for (dst, src) in out.channels.iter_mut().zip(&mix.channels) {
        for (i, d) in dst.iter_mut().enumerate() {
            let pos = (at(m0 + i as i64) - first as f64).max(0.0);
            let i0 = pos.floor() as usize;
            let fr = (pos - i0 as f64) as f32;
            let a = src.get(i0).copied().unwrap_or(0.0);
            let b = src.get(i0 + 1).copied().unwrap_or(a);
            *d = a + (b - a) * fr;
        }
    }
    out
}

/// A clip's source sound: `len` samples from sample `m0` of the source's own time, at the
/// sequence's sample rate (a media source's audio, or a nested sequence's mix).
pub(crate) type SourceAudio<'a> = &'a dyn Fn(i64, usize) -> Option<AudioBuffer>;

/// The clip's audio after speed/reverse and clip effects (before clip gain, Volume and Panner) for
/// the timeline samples of `win`, `w` channels; `own` is the chain of a reader that keeps its own, else `saved` says which shared chains.
fn effected(item: &TrackItem, src: SourceAudio, win: Window, w: usize, saved: SavedChains<'_>, own: Option<&mut Option<Chain>>) -> Vec<Vec<f32>> {
    let Window { start: a0, frames: n, sr } = win;
    let read = |x0: i64, len: usize| raw_channels(item, src, x0, len, sr, w);
    match own {
        _ if !crate::audio_fx::has_effects(item) => read(a0, n),
        Some(own) => crate::audio_fx::process_own(own, item, a0, n, sr, &read),
        None => crate::audio_fx::process_for_source(item, a0, n, sr, &read, saved),
    }
}

/// One clip's own signal for timeline samples `[start, start + frames)` (sequence rate): clip gain
/// and clip effects, without Volume / Channel Volume / Panner, transitions or Mute (silence outside
/// the clip). Loudness Auto-Match and ducking analyse this. `None` when the clip has no audio
/// source (nested sequences are not analysed).
pub fn clip_signal(item: &TrackItem, start: i64, frames: usize, sr: u32, sources: &dyn SourceProvider) -> Option<[Vec<f32>; 2]> {
    let src = sources.source(item.item)?;
    if !src.info().has_audio() {
        return None;
    }
    let mut out = [vec![0.0f32; frames], vec![0.0f32; frames]];
    let a0 = start.max(item.start.to_units_floor(sr as i64));
    let a1 = (start + frames as i64).min(item.end().to_units_floor(sr as i64));
    if a1 > a0 {
        let n = (a1 - a0) as usize;
        let off = (a0 - start) as usize;
        let g = db_to_gain(item.gain_db);
        let buf = effected(
            item,
            &|m0, len| src.audio_stream(item.audio_stream, m0, len, sr).ok(),
            Window { start: a0, frames: n, sr },
            2,
            SavedChains { source: Some(&src), states: SAVED_STATES },
            None,
        );
        for (dst, b) in out.iter_mut().zip(&buf) {
            for (d, x) in dst[off..off + n].iter_mut().zip(b) {
                *d = x * g;
            }
        }
    }
    Some(out)
}

/// Whether a clip plays one source channel on both sides: a mono source, or one picked channel
/// (Modify ▸ Audio Channels, Breakout to Mono). Loudness Auto-Match measures such a clip as the one
/// channel it is, as BS.1770 (and ffmpeg's `ebur128`) measure a mono programme, not as the
/// dual-mono pair [`clip_signal`] plays, which reads 3 LU louder. `None` when the clip has no
/// audio source.
pub fn clip_is_mono(item: &TrackItem, sources: &dyn SourceProvider) -> Option<bool> {
    let src = sources.source(item.item)?;
    let available = src.info().audio_streams.get(item.audio_stream)?.channels as usize;
    let (left, right) = source_pair(item, available);
    Some(left == right)
}

/// A sequence's sample rate as the mixer runs it: a damaged project can claim any rate, and the
/// request sizing in [`nested_mix`] and the mixing in `mixer::mix_graph_at` must agree.
pub(crate) fn bounded_sample_rate(rate: u32) -> u32 {
    rate.clamp(1_000, 768_000)
}

/// Fastest varispeed a clip is read at (Premiere's 10 000 %): a project can store any number, and
/// the speed multiplies the source window a playback block requests.
const MAX_CLIP_SPEED: f64 = 100.0;

/// The speed a clip's audio is read at: its own, held to what [`MAX_CLIP_SPEED`] allows.
pub(crate) fn read_speed(item: &TrackItem) -> f64 {
    item.speed.abs().clamp(1e-6, MAX_CLIP_SPEED)
}

/// The clip's audio (after speed/reverse) for timeline samples `[x0, x0 + len)` as `w` channels
/// (2: stereo, mono sources on both sides, 5.1 sources folded down; 6: 5.1), with silence outside
/// the clip.
fn raw_channels(item: &TrackItem, src: SourceAudio, x0: i64, len: usize, sr: u32, w: usize) -> Vec<Vec<f32>> {
    let mut out = vec![vec![0.0f32; len]; w];
    let item_s0 = item.start.to_units_floor(sr as i64);
    let item_s1 = item.end().to_units_floor(sr as i64);
    let a0 = x0.max(item_s0);
    let a1 = (x0 + len as i64).min(item_s1);
    if a1 <= a0 {
        return out;
    }
    let n = (a1 - a0) as usize;
    let off = (a0 - x0) as usize;
    let speed = read_speed(item);
    // Block starts follow the speed the span is read at, or consecutive blocks of a clip above the cap would leave gaps.
    let at = Tick::from_units(a0, sr as i64);
    let src_start_ticks = if speed == item.speed.abs() { item.source_time_at(at) } else { TrackItem { speed, ..item.clone() }.source_time_at(at) };
    let remixed = crate::remix::read(item, &|m0, len| src(m0, len), a0 - item_s0, n, sr);
    let buf = if remixed.is_some() {
        remixed
    } else if (speed - 1.0).abs() < 1e-9 && !item.reverse {
        src(src_start_ticks.to_units_floor(sr as i64), n)
    } else if let Some(stretched) = crate::stretch::applies(item, speed).then(|| crate::stretch::read(item, src, a0, n, sr, w)).flatten() {
        // Maintain Audio Pitch: time-stretched (falls back to varispeed for a span too long to read)
        Some(stretched)
    } else {
        // varispeed: read a longer span and resample linearly from the exact source position of a0,
        // its fraction of a sample included, so a span sounds the same however requests cut it
        let span = ((n as f64) * speed).ceil() as usize + 2;
        let whole = src_start_ticks.to_units_floor(sr as i64);
        let frac = (src_start_ticks.0 as i128 * sr as i128).rem_euclid(TICKS_PER_SECOND as i128) as f64 / TICKS_PER_SECOND as f64;
        let s0 = if item.reverse { whole - span as i64 } else { whole };
        src(s0, span + 1).map(|raw| {
            let mut b = AudioBuffer::silence(sr, raw.channel_count(), n);
            for (c, ch) in raw.channels.iter().enumerate() {
                for i in 0..n {
                    let pos = if item.reverse { span as f64 - 1.0 + frac - i as f64 * speed } else { frac + i as f64 * speed };
                    let i0 = pos.floor().max(0.0) as usize;
                    let fr = (pos - i0 as f64) as f32;
                    let a = ch.get(i0).copied().unwrap_or(0.0);
                    let bb = ch.get(i0 + 1).copied().unwrap_or(a);
                    b.channels[c][i] = a + (bb - a) * fr;
                }
            }
            b
        })
    };
    let Some(buf) = buf else { return out };
    if buf.channels.is_empty() {
        return out;
    }
    if w == 2 {
        // a 5.1 source (or a six-channel pick) folds down with ITU-R BS.775, as the Mix and the
        // Source Monitor do: picking its first two channels would drop C (dialogue) and surrounds
        if let Some(six) = source_51_fold(item, buf.channel_count()) {
            let picked: Vec<&[f32]> = six.iter().filter_map(|&c| buf.channels.get(c).map(Vec::as_slice)).collect();
            let conv = chans::convert(&picked, Layout::Surround51, Layout::Stereo, Mixdown::FrontRear);
            for (dst, ch) in out.iter_mut().zip(&conv) {
                let m = n.min(ch.len());
                dst[off..off + m].copy_from_slice(&ch[..m]);
            }
            return out;
        }
        let (left, right) = source_pair(item, buf.channel_count());
        for (c, dst) in out.iter_mut().enumerate() {
            let ch = &buf.channels[if c == 0 { left } else { right }];
            let m = n.min(ch.len());
            dst[off..off + m].copy_from_slice(&ch[..m]);
        }
        return out;
    }
    // 5.1 track: pick or upmix the source channels
    let picked: Vec<&[f32]> = source_51(item, buf.channel_count()).iter().map(|&c| buf.channels[c].as_slice()).collect();
    let layout = Layout::from_channels(picked.len());
    let conv =
        if picked.len() == 6 { picked.iter().map(|c| c.to_vec()).collect() } else { chans::convert(&picked, layout, Layout::Surround51, Mixdown::FrontRear) };
    for (dst, ch) in out.iter_mut().zip(&conv) {
        let m = n.min(ch.len());
        dst[off..off + m].copy_from_slice(&ch[..m]);
    }
    out
}

/// The source channels (of `available`) a clip plays on a track of `w` channels (2 or 6), as
/// [`raw_channels`] picks them: a six-channel fold-down, its [`source_pair`], or its [`source_51`]
/// channels. Maintain Audio Pitch aligns its grains on these and stretches only these.
pub fn played_channels(item: &TrackItem, available: usize, w: usize) -> Vec<usize> {
    let mut v = if w == 2 {
        source_51_fold(item, available).unwrap_or_else(|| {
            let (l, r) = source_pair(item, available);
            vec![l, r]
        })
    } else {
        source_51(item, available)
    };
    v.retain(|&c| c < available);
    v.sort_unstable();
    v.dedup();
    v
}

/// The source channels a clip on a 5.1 track plays: six picked channels (Modify ▸ Audio Channels),
/// else the source's first six; a mono pick or source gives one channel (upmixed to C), a stereo
/// pick or 2–5 channel source gives two (upmixed to L/R).
pub fn source_51(item: &TrackItem, available: usize) -> Vec<usize> {
    let ok = |c: u16| if (c as usize) < available { c as usize } else { 0 };
    match item.source_channels.len() {
        0 => match available {
            0 | 1 => vec![0],
            2..=5 => vec![0, 1],
            _ => (0..6).collect(),
        },
        1 => vec![ok(item.source_channels[0])],
        2..=5 => vec![ok(item.source_channels[0]), ok(item.source_channels[1])],
        _ => item.source_channels.iter().take(6).map(|&c| ok(c)).collect(),
    }
}

/// The six source channels (L, R, C, LFE, Ls, Rs) a clip on a stereo track folds down: a six-channel
/// pick (Modify ▸ Audio Channels), else all of a six-channel source. `None` plays [`source_pair`]
/// (sources with another channel count have no known 5.1 layout).
fn source_51_fold(item: &TrackItem, available: usize) -> Option<Vec<usize>> {
    match item.source_channels.len() {
        0 if available == 6 => Some((0..6).collect()),
        6.. => Some(source_51(item, available)),
        _ => None,
    }
}

/// The source channels (left, right) an audio clip plays: its `source_channels` (one = mono on
/// both sides; Modify ▸ Audio Channels, Breakout to Mono), else the first two (mono sources on
/// both sides). Channels the source doesn't have fall back to the first.
pub fn source_pair(item: &TrackItem, available: usize) -> (usize, usize) {
    let ok = |c: u16| if (c as usize) < available { c as usize } else { 0 };
    match item.source_channels.as_slice() {
        [] => (0, if available >= 2 { 1 } else { 0 }),
        [m] => (ok(*m), ok(*m)),
        [l, r, ..] => (ok(*l), ok(*r)),
    }
}

/// Peak (min, max) pairs per bucket of `bucket` samples for channel `ch` — waveform display.
pub fn peaks(buf: &AudioBuffer, ch: usize, bucket: usize) -> Vec<(f32, f32)> {
    let Some(c) = buf.channels.get(ch) else { return Vec::new() };
    c.chunks(bucket.max(1)).map(|b| b.iter().fold((0f32, 0f32), |(lo, hi), s| (lo.min(*s), hi.max(*s)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(speed: f64) -> TrackItem {
        serde_json::from_value(serde_json::json!({
            "id": 1, "item": 2, "name": "m", "label": "Violet", "start": 0, "duration": Tick::from_seconds_f64(1.0).0, "source_in": 0,
            "speed": speed, "enabled": true, "effects": []
        }))
        .expect("track item")
    }

    /// Sample value = media sample index / 1e6, everywhere.
    fn ramp(m: i64, len: usize) -> Option<AudioBuffer> {
        let ch: Vec<f32> = (0..len as i64).map(|k| (m + k) as f32 / 1e6).collect();
        Some(AudioBuffer { sample_rate: 48_000, channels: vec![ch.clone(), ch] })
    }

    #[test]
    fn transition_handles_of_a_clip_above_the_speed_cap_line_up_with_its_audio() {
        // A 1000x clip is read at 100x: half a second of head handle is 50 s of source, not 500 s.
        let mut it = item(1000.0);
        it.start = Tick::from_seconds_f64(2.0);
        it.source_in = Tick::from_seconds_f64(600.0);
        let ext = with_handles(&it, Tick::from_seconds_f64(1.5), Tick::from_seconds_f64(3.0));
        assert_eq!(ext.source_in, Tick::from_seconds_f64(550.0));
        // read at the capped speed, the extended item is at the original in point where the clip starts
        assert_eq!(TrackItem { speed: MAX_CLIP_SPEED, ..ext }.source_time_at(it.start), it.source_in);
    }

    #[test]
    fn blocks_of_a_clip_above_the_speed_cap_stay_contiguous() {
        let it = item(1000.0);
        let whole = raw_channels(&it, &ramp, 0, 200, 48_000, 2);
        let second = raw_channels(&it, &ramp, 100, 100, 48_000, 2);
        assert!((second[0][0] - whole[0][100]).abs() < 1e-4, "block 2 starts at {}, the whole read has {} there", second[0][0], whole[0][100]);
    }

    /// A slowed clip reads its source from the exact position of a request's first sample, its
    /// fraction of a source sample included: a span sounds the same however the requests cut it.
    #[test]
    fn a_varispeed_span_is_the_same_however_the_requests_cut_it() {
        for (speed, reverse) in [(0.37, false), (0.5, false), (0.75, false), (0.37, true), (0.5, true)] {
            let mut it = item(speed);
            it.reverse = reverse;
            let whole = raw_channels(&it, &ramp, 0, 1000, 48_000, 2);
            for k in [1usize, 63, 64, 101, 333] {
                let head = raw_channels(&it, &ramp, 0, k, 48_000, 2);
                let tail = raw_channels(&it, &ramp, k as i64, 1000 - k, 48_000, 2);
                let cut: Vec<f32> = head[0].iter().chain(&tail[0]).copied().collect();
                let off = whole[0].iter().zip(&cut).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
                assert!(off < 2e-8, "{speed}× (reversed: {reverse}) cut at {k}: off by {off} (a source sample is 1e-6)");
            }
        }
    }
}
