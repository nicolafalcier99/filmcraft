//! The sound a clip's waveform is drawn from is the sound the mixer plays of the clip.

use filmcraft_project::multicam::{Camera, MulticamAudio, MulticamSel, MulticamSource};
use filmcraft_project::{AudioChannels, EffectInstance, ParamValue, TrackId, TrackItem, TrackKind, find_effect};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick, TimeRange};

use crate::audio::mix_for_waveform;
use crate::audio_fx::shapes_sound;
use crate::clip_sound::{ClipSound, same_sound, sound_key};
use crate::mixer::LiveMix;
use crate::mixer_tests::support::{Rig, SR, kf, noise};

fn tone(i: i64, hz: f64) -> f32 {
    ((i as f64 * hz / SR as f64 * std::f64::consts::TAU).sin() * 0.5) as f32
}

fn effect(id: &str, params: &[(&str, f64)]) -> EffectInstance {
    let mut e = find_effect(id).unwrap_or_else(|| panic!("no effect {id}")).instance();
    for (p, v) in params {
        e.param_mut(p).unwrap_or_else(|| panic!("{id} has no {p}")).value = ParamValue::Float(*v);
    }
    e
}

fn seconds(s: f64) -> Tick {
    Tick((s * TICKS_PER_SECOND as f64) as i64)
}

/// The rig's one clip, 2 s of its sound from 1 s in, at 2.5 s of the timeline.
fn trimmed(signal: fn(i64, usize) -> f32) -> Rig {
    let mut r = Rig::new(&[signal]);
    let it = clip(&mut r);
    (it.start, it.source_in, it.duration) = (seconds(2.5), seconds(1.0), seconds(2.0));
    r
}

fn clip(r: &mut Rig) -> &mut TrackItem {
    &mut r.track(0).items[0]
}

/// The whole clip as its waveform job reads it, in steps of `step`.
fn read(r: &Rig, step: usize) -> Vec<Vec<f32>> {
    let id = r.p.sequence(r.seq).unwrap().audio_tracks[0].items[0].id;
    let mut sound = ClipSound::of(&r.p, r.seq, id, &r.map).expect("the clip has a sound");
    let mut out: Vec<Vec<f32>> = Vec::new();
    let mut at = 0;
    while at < sound.len() {
        let n = step.min((sound.len() - at) as usize);
        let part = sound.read(at, n).expect("a read");
        out.resize(part.len(), Vec::new());
        out.iter_mut().zip(part).for_each(|(o, p)| o.extend(p));
        at += n as i64;
    }
    out
}

fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn a_low_pass_lowers_a_high_tone_and_leaves_a_low_one() {
    let level = |signal: fn(i64, usize) -> f32| {
        let mut r = trimmed(signal);
        clip(&mut r).effects.push(effect("lowpass", &[("cutoff", 800.0)]));
        // past the first moments, in which the filter settles
        loudest(&read(&r, 48_000)[0][4_800..])
    };
    let (high, low) = (level(|i, _| tone(i, 8_000.0)), level(|i, _| tone(i, 100.0)));
    assert!(high < 0.05, "8 kHz is nearly gone: {high}");
    assert!((low - 0.5).abs() < 0.02, "100 Hz is as it was: {low}");
}

/// The rig's clip in a sequence of its own, which a clip of another one plays from half a second in: 2 s at 2.5 s.
fn nested(signal: fn(i64, usize) -> f32) -> Rig {
    let mut r = Rig::new(&[signal]);
    let settings = r.p.sequence(r.seq).unwrap().settings.clone();
    let outer = r.p.new_sequence("outer", settings, 0, 1, None);
    let range = TimeRange::new(seconds(0.5), seconds(2.0));
    let nest = r.p.make_track_item(r.seq, TrackKind::Audio, seconds(2.5), range, FrameRate::FPS_24).unwrap();
    clip(&mut r).effects.push(effect("distortion", &[]));
    r.seq = outer;
    r.track(0).items.push(nest);
    r
}

/// The wave's samples are those the mixer plays, however the two cut their reads.
fn drawn_as_played(r: &Rig, what: &str) {
    let first = (2.5 * SR as f64) as i64;
    let played = r.mix_cut(first, 2 * SR as usize, &[512, 1_000, 37], None);
    let drawn = read(r, 30_000);
    assert_eq!(drawn.len(), 2);
    assert!(loudest(&played[0]) > 0.01, "{what} is heard");
    for (played, drawn) in played.iter().zip(&drawn) {
        assert_eq!(played.len(), drawn.len());
        let off = played.iter().zip(drawn).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 1e-4, "{what}: {off} off");
    }
}

/// Trimmed, retimed and reversed, through effects with and without memory and latency, a file's sound and a nested
/// sequence's: sample for sample what comes out of the mixer.
#[test]
fn it_is_what_the_mixer_plays_of_the_clip() {
    let chains: [&[(&str, &[(&str, f64)])]; 7] = [
        &[("lowpass", &[("cutoff", 1_200.0)])],
        &[("dynamics", &[("threshold", -30.0), ("ratio", 8.0)])],
        &[("distortion", &[])],
        &[("studio_reverb", &[]), ("delay", &[])],
        &[("hard_limiter", &[("max", -12.0)])],
        &[("fft_filter", &[])],
        &[("denoise", &[]), ("volume_a", &[("level", -6.0)]), ("convolution_reverb", &[])],
    ];
    let timings = [(1.0, false, false), (0.5, false, false), (2.0, false, false), (1.0, true, false), (2.0, true, false), (0.5, false, true)];
    for (k, chain) in chains.iter().enumerate() {
        for (speed, reverse, maintain_pitch) in timings {
            // every timing with the first chain, every chain at the clip's own speed
            if k > 0 && (speed != 1.0 || reverse) {
                continue;
            }
            let mut r = trimmed(noise);
            let it = clip(&mut r);
            (it.speed, it.reverse, it.maintain_pitch) = (speed, reverse, maintain_pitch);
            it.effects.extend(chain.iter().map(|(id, params)| effect(id, params)));
            drawn_as_played(&r, &format!("{chain:?} at speed {speed}, reversed {reverse}, pitch kept {maintain_pitch}"));
        }
    }
    let mut r = nested(noise);
    let dry = read(&r, 30_000);
    clip(&mut r).effects.push(effect("lowpass", &[("cutoff", 1_200.0)]));
    assert!(loudest(&read(&r, 30_000)[0]) < 0.7 * loudest(&dry[0]), "the premise: the low-pass on the nest is heard");
    drawn_as_played(&r, "a nest with a low-pass");
}

/// While a clip plays, a waveform job reads on from the very sample the mixer needs next: the mixer still finds its own
/// running effects there, and plays the same samples as without the job.
#[test]
fn a_read_for_the_waveform_leaves_the_playing_clips_effects_alone() {
    let (first, half) = ((2.5 * SR as f64) as i64, SR);
    let played = |disturbed: bool| {
        let mut r = trimmed(noise);
        // its sweep goes on from where it was started, so a chain started again sounds other
        clip(&mut r).effects.push(effect("phaser", &[]));
        let id = clip(&mut r).id;
        r.mix(first, half as usize);
        if disturbed {
            let mut sound = ClipSound::of(&r.p, r.seq, id, &r.map).unwrap();
            assert!(loudest(&sound.read(half, 10_000).unwrap()[0]) > 0.01);
        }
        r.mix(first + half, 10_000)
    };
    let (alone, disturbed) = (played(false), played(true));
    assert!(loudest(&alone[0]) > 0.01);
    assert!(alone == disturbed, "the mixer had to start its effects again");
}

/// An effect that hands its sound out late does not shift the wave: a click stays at its time.
#[test]
fn latency_does_not_shift_a_click() {
    // a second into the clip
    fn click(i: i64, _: usize) -> f32 {
        if i == 2 * SR { 0.9 } else { 0.0 }
    }
    for id in ["fft_filter", "convolution_reverb", "declicker", "hard_limiter"] {
        assert!(id == "hard_limiter" || crate::audio_fx::latency(id, SR as u32) > 0, "the premise: {id} is late");
        let mut r = trimmed(click);
        clip(&mut r).effects.push(effect(id, if id == "convolution_reverb" { &[("mix", 0.0)] } else { &[] }));
        let drawn = &read(&r, 20_000)[0];
        let at = (0..drawn.len()).max_by(|a, b| drawn[*a].abs().total_cmp(&drawn[*b].abs())).unwrap();
        assert!(at.abs_diff(SR as usize) <= 2, "{id}: the click is at {at}");
        assert!(drawn[at].abs() > 0.05, "{id}: the click is there: {}", drawn[at]);
    }
}

#[test]
fn a_keyframed_effect_changes_the_sound_along_the_clip() {
    let mut r = trimmed(|i, _| tone(i, 6_000.0));
    let mut e = effect("lowpass", &[]);
    for (s, hz) in [(1, 18_000.0), (3, 200.0)] {
        // keyframes are at media times: the clip plays 1 s to 3 s of its media
        e.param_mut("cutoff").unwrap().keyframes.push(kf(s * SR, hz));
    }
    clip(&mut r).effects.push(e);
    let drawn = &read(&r, 48_000)[0];
    let (start, end) = (loudest(&drawn[4_800..9_600]), loudest(&drawn[90_000..]));
    assert!(start > 0.4 && end < 0.1, "open at the start ({start}), closed at the end ({end})");
}

/// The clip keeps its length: what an echo adds past its end is not read.
#[test]
fn nothing_is_read_past_the_clips_end_or_before_its_start() {
    let mut r = trimmed(noise);
    clip(&mut r).effects.push(effect("delay", &[("delay", 0.5)]));
    let id = clip(&mut r).id;
    let mut sound = ClipSound::of(&r.p, r.seq, id, &r.map).unwrap();
    assert_eq!(sound.len(), 2 * SR);
    let edge = sound.read(2 * SR - 1_000, 5_000).unwrap();
    assert!(loudest(&edge[0][..1_000]) > 0.01);
    assert_eq!(loudest(&edge[0][1_000..]), 0.0);
    assert_eq!(loudest(&sound.read(-3_000, 3_000).unwrap()[0]), 0.0);
}

/// On a 5.1 track a mono clip plays on the centre speaker alone; its wave is as high as on any other track.
#[test]
fn a_mono_clip_on_a_surround_track_keeps_its_height() {
    let mut r = Rig::with_channels(&[|i, _| tone(i, 100.0)], 1);
    clip(&mut r).effects.push(effect("lowpass", &[("cutoff", 5_000.0)]));
    r.track(0).channels = AudioChannels::Surround51;
    let drawn = read(&r, 48_000);
    assert_eq!(drawn.len(), 1);
    assert!((loudest(&drawn[0][4_800..]) - 0.5).abs() < 0.02);
}

#[test]
fn volume_and_centred_panning_do_not_shape_a_sound_and_other_effects_do() {
    let mut r = Rig::new(&[noise]);
    let it = clip(&mut r);
    it.effect_mut("volume").unwrap().param_mut("level").unwrap().value = ParamValue::Float(-9.0);
    for id in ["balance_a", "loudness_radar"] {
        it.effects.push(effect(id, &[]));
    }
    assert!(!shapes_sound(it));
    it.effects.push(effect("lowpass", &[]));
    assert!(shapes_sound(it));
    it.effects.last_mut().unwrap().enabled = false;
    assert!(!shapes_sound(it), "switched off");
}

type Change = fn(&mut TrackItem);

#[test]
fn the_key_follows_the_sound_and_not_the_clips_place_or_gains() {
    let mut r = trimmed(noise);
    clip(&mut r).effects.extend([effect("lowpass", &[]), effect("distortion", &[])]);
    let key = |r: &mut Rig| sound_key(SR as u32, 2, clip(r));
    let before = key(&mut r);
    assert_ne!(sound_key(44_100, 2, clip(&mut r)), before, "another rate");
    assert_ne!(sound_key(SR as u32, 6, clip(&mut r)), before, "a 5.1 track");
    let same: [(&str, Change); 4] = [
        ("moved", |it| it.start = seconds(7.0)),
        ("gain", |it| it.gain_db = -4.0),
        ("Volume", |it| it.effect_mut("volume").unwrap().param_mut("level").unwrap().value = ParamValue::Float(-20.0)),
        ("Volume switched off", |it| it.effect_mut("volume").unwrap().enabled = false),
    ];
    let other: [(&str, Change); 15] = [
        ("Panner", |it| it.effect_mut("panner").unwrap().param_mut("balance").unwrap().value = ParamValue::Float(50.0)),
        ("Channel Volume", |it| it.effect_mut("channel_volume").unwrap().param_mut("left").unwrap().value = ParamValue::Float(-6.0)),
        ("a Channel Volume keyframe", |it| it.effect_mut("channel_volume").unwrap().param_mut("right").unwrap().keyframes.push(kf(SR, -6.0))),
        ("a Panner keyframe", |it| it.effect_mut("panner").unwrap().param_mut("balance").unwrap().keyframes.push(kf(SR, 20.0))),
        ("Channel Volume on", |it| it.effect_mut("channel_volume").unwrap().param_mut("right").unwrap().value = ParamValue::Float(-3.0)),
        ("Panner on", |it| it.effect_mut("panner").unwrap().param_mut("balance").unwrap().value = ParamValue::Float(-10.0)),
        ("a value", |it| it.effect_mut("lowpass").unwrap().param_mut("cutoff").unwrap().value = ParamValue::Float(321.0)),
        ("a keyframe", |it| {
            let p = it.effect_mut("lowpass").unwrap().param_mut("cutoff").unwrap();
            p.keyframes.push(kf(SR, 900.0));
        }),
        ("bypassed", |it| it.effect_mut("lowpass").unwrap().enabled = false),
        ("removed", |it| drop(it.effects.pop())),
        ("reordered", |it| {
            let n = it.effects.len();
            it.effects.swap(n - 1, n - 2);
        }),
        ("trimmed", |it| it.duration = seconds(1.5)),
        ("slipped", |it| it.source_in = seconds(1.5)),
        ("faster", |it| it.speed = 2.0),
        ("reversed", |it| it.reverse = true),
    ];
    let stored = clip(&mut r).clone();
    let mut changed = |change: Change| {
        change(clip(&mut r));
        let now = key(&mut r);
        assert_eq!(same_sound(&stored, clip(&mut r)), now == before, "told apart without the key as well");
        *clip(&mut r) = stored.clone();
        now
    };
    for (what, change) in same {
        assert_eq!(changed(change), before, "{what}");
    }
    for (what, change) in other {
        assert_ne!(changed(change), before, "{what}");
    }
    let off: [(&str, &str); 2] = [("channel_volume", "left"), ("panner", "balance")];
    for (id, param) in off {
        clip(&mut r).effect_mut(id).unwrap().param_mut(param).unwrap().value = ParamValue::Float(-6.0);
        let on = key(&mut r);
        assert_ne!(on, before, "{id} off the middle");
        let placed = clip(&mut r).clone();
        clip(&mut r).effect_mut(id).unwrap().enabled = false;
        assert_eq!(key(&mut r), before, "{id} switched off");
        assert!(!same_sound(&placed, clip(&mut r)), "{id} switched off, told apart without the key");
        *clip(&mut r) = stored.clone();
    }
    clip(&mut r).effect_mut("channel_volume").unwrap().param_mut("left").unwrap().value = ParamValue::Float(-6.0);
    let unbypassed = clip(&mut r).clone();
    clip(&mut r).effect_mut("channel_volume").unwrap().param_mut("bypass").unwrap().value = ParamValue::Bool(true);
    assert_eq!(key(&mut r), before, "Channel Volume bypassed");
    assert!(!same_sound(&unbypassed, clip(&mut r)), "Channel Volume bypassed, told apart without the key");
}

/// Channel Volume and Panner are heard of each channel, keyframes included: the wave's samples have them.
#[test]
fn channel_volume_and_panner_are_drawn_as_played() {
    let mut r = trimmed(noise);
    let it = clip(&mut r);
    it.effect_mut("panner").unwrap().param_mut("balance").unwrap().value = ParamValue::Float(60.0);
    let level = it.effect_mut("channel_volume").unwrap().param_mut("left").unwrap();
    level.keyframes = vec![kf(SR, 0.0), kf(3 * SR, -30.0)];
    assert!(shapes_sound(it));
    drawn_as_played(&r, "Channel Volume and Panner");
    // each control keyframed and alone, with no static value off the middle beside it
    for (id, param, value) in [("channel_volume", "left", -30.0), ("panner", "balance", 80.0)] {
        let mut r = trimmed(noise);
        let it = clip(&mut r);
        it.effect_mut(id).unwrap().param_mut(param).unwrap().keyframes = vec![kf(SR, 0.0), kf(3 * SR, value)];
        assert!(shapes_sound(it), "{id} keyframed");
        drawn_as_played(&r, id);
    }
    // the ambisonics panner and the Balance effect move nothing until they are off the middle
    for (id, param) in [("balance_a", "balance"), ("panner_ambisonics", "pan")] {
        let mut r = trimmed(noise);
        let it = clip(&mut r);
        it.effects.push(effect(id, &[]));
        assert!(!shapes_sound(it), "{id} in the middle");
        it.effects.last_mut().unwrap().param_mut(param).unwrap().keyframes = vec![kf(SR, 0.0), kf(3 * SR, 90.0)];
        assert!(shapes_sound(it), "{id} keyframed");
    }
}

/// Two mixes that differ only in the track that is muted, as the peaks of two cameras of one source are, read on in
/// the same steps: neither goes on with the other's running effects.
#[test]
fn mixes_with_other_tracks_muted_do_not_share_their_effects() {
    let mut r = Rig::new(&[noise, |i, _| tone(i, 330.0)]);
    for k in 0..2 {
        r.track(k).effects.push(effect("delay", &[("delay", 0.25), ("mix", 80.0), ("feedback", 60.0)]));
    }
    // a length no other test stops at: the running effects are kept for all of them
    let (cut, more) = (31_337, 24_000);
    let waveform = |r: &Rig, start: i64, n: usize| mix_for_waveform(&r.p, r.p.sequence(r.seq).unwrap(), start, n, &r.map).channels;
    let hear = |r: &mut Rig, k: usize| {
        for t in 0..2 {
            r.track(t).muted = t != k;
        }
    };
    hear(&mut r, 0);
    let whole = waveform(&r, 0, cut + more);
    waveform(&r, 0, cut);
    hear(&mut r, 1);
    waveform(&r, 0, cut);
    hear(&mut r, 0);
    let on = waveform(&r, cut as i64, more);
    let off = whole[0][cut..].iter().zip(&on[0]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(off < 1e-4, "{off} off");
}

/// A render of a cut from one camera to the other, of a source that switches audio and has a Delay on its Mix, goes on
/// with the running echo as playback does: the camera before the cut stays in it, wherever the cut lies in a block.
#[test]
fn a_camera_cut_renders_as_it_plays() {
    let mut r = Rig::new(&[noise, |i, _| tone(i, 330.0)]);
    let source = r.p.sequence_mut(r.seq).unwrap();
    let cameras = source
        .audio_tracks
        .iter()
        .enumerate()
        .map(|(k, t)| Camera {
            name: format!("camera {k}"),
            video_track: Some(TrackId(9_000 + k as u64)),
            audio_tracks: vec![t.id],
            enabled: true,
            source: None,
        })
        .collect();
    source.multicam = Some(MulticamSource { cameras, audio: MulticamAudio::SwitchAudio, sync: String::new() });
    source.master_effects.push(effect("delay", &[("delay", 0.25), ("mix", 80.0), ("feedback", 60.0)]));
    let settings = source.settings.clone();
    let outer = r.p.new_sequence("outer", settings, 0, 1, None);
    // 29 frames of each camera
    let cut = 58_000;
    let part = |p: &mut filmcraft_project::Project, from: i64, angle: u32| {
        let range = TimeRange::new(Tick::from_units(from, SR), Tick::from_units(cut, SR));
        let mut it = p.make_track_item(r.seq, TrackKind::Audio, Tick::from_units(from, SR), range, FrameRate::FPS_24).unwrap();
        it.multicam = Some(MulticamSel { enabled: true, angle });
        it
    };
    let parts = [part(&mut r.p, 0, 0), part(&mut r.p, cut, 1)];
    r.seq = outer;
    r.track(0).items.extend(parts);
    let live = LiveMix::default();
    for block in [cut as usize, 37_000] {
        let rendered = r.mix_cut(0, 2 * cut as usize, &[block], None);
        let played = r.mix_cut(0, 2 * cut as usize, &[block], Some(&live));
        let off = rendered[0].iter().zip(&played[0]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 1e-6, "blocks of {block}: {off} off");
    }
}

/// Sound that every kind of effect has something to do with: each channel its own, loud words and pauses, high and low
/// tones, mains hum, a steady hiss and clicks.
fn mixed(i: i64, c: usize) -> f32 {
    let word = if (i / 12_000) % 2 == 0 { 1.0 } else { 0.03 };
    let tones = tone(i, if c == 0 { 220.0 } else { 330.0 }) * 0.9 + tone(i, 6_000.0) * 0.5 + tone(i, 1_000.0) * 0.3;
    let hum = tone(i, 60.0) * 0.2;
    let click = if i % 7_001 < 3 { 0.6 } else { 0.0 };
    tones * word * if c == 0 { 1.0 } else { 0.5 } + hum + noise(i, c) * 0.1 + click
}

/// A clip's sound as its waveform has it: the lowest and highest of every 256 samples, averaged over the channels.
fn peaks(r: &Rig) -> Vec<(f32, f32)> {
    let channels = read(r, 48_000);
    let n = channels.len() as f32;
    (0..channels[0].len() / 256)
        .map(|k| {
            channels.iter().fold((0.0, 0.0), |(low, high), c| {
                let (l, h) = c[k * 256..(k + 1) * 256].iter().fold((0f32, 0f32), |(l, h), v| (l.min(*v), h.max(*v)));
                (low + l / n, high + h / n)
            })
        })
        .collect()
}

/// Every audio effect a clip can have: its main values change the waveform. The ones named in `SAME` cannot by what a
/// waveform is, one shape of the lowest and highest level over all channels; a new effect needs a row here.
#[test]
fn every_audio_effect_shows_its_main_value_on_the_wave() {
    use ParamValue::{Bool, Choice, Float};
    type Values = &'static [(&'static str, ParamValue)];
    let rows: Vec<(&str, Values, Values)> = vec![
        ("amplify", &[], &[("gain", Float(-12.0))]),
        ("channel_mixer_a", &[], &[("l_from_l", Float(20.0))]),
        ("channel_volume_a", &[], &[("left", Float(-20.0))]),
        ("deesser", &[("threshold", Float(0.0))], &[("threshold", Float(-40.0)), ("reduction", Float(24.0))]),
        ("dynamics_rack", &[], &[("comp_on", Bool(true)), ("comp_threshold", Float(-30.0)), ("comp_ratio", Float(10.0))]),
        ("dynamics", &[("threshold", Float(0.0))], &[("threshold", Float(-30.0))]),
        ("hard_limiter", &[], &[("max", Float(-18.0))]),
        ("multiband_compressor", &[("b2_threshold", Float(0.0))], &[("b2_threshold", Float(-40.0))]),
        ("single_band_compressor", &[("threshold", Float(0.0))], &[("threshold", Float(-30.0))]),
        ("tube_compressor", &[("threshold", Float(0.0))], &[("threshold", Float(-30.0))]),
        ("analog_delay", &[("wet", Float(0.0))], &[("wet", Float(100.0))]),
        ("delay", &[("mix", Float(0.0))], &[("mix", Float(80.0)), ("delay", Float(0.25))]),
        ("multitap_delay", &[("mix", Float(0.0))], &[("mix", Float(80.0))]),
        ("bandpass", &[("center", Float(220.0))], &[("center", Float(8_000.0))]),
        ("bass", &[], &[("boost", Float(12.0))]),
        ("fft_filter", &[], &[("p3_gain", Float(-30.0))]),
        ("graphic_eq", &[], &[("b4", Float(-24.0))]),
        ("graphic_eq_20", &[], &[("b7", Float(-24.0))]),
        ("graphic_eq_30", &[], &[("b11", Float(-24.0))]),
        ("highpass", &[("cutoff", Float(20.0))], &[("cutoff", Float(2_000.0))]),
        ("lowpass", &[("cutoff", Float(20_000.0))], &[("cutoff", Float(500.0))]),
        ("notch", &[("n1_on", Bool(false))], &[("n1_on", Bool(true)), ("n1_gain", Float(-90.0))]),
        ("parametric_eq", &[], &[("b1_gain", Float(-30.0))]),
        ("scientific_filter", &[("cutoff", Float(20_000.0))], &[("cutoff", Float(200.0))]),
        ("simple_notch", &[("center", Float(4_000.0))], &[("center", Float(220.0)), ("q", Float(0.5))]),
        ("simple_eq", &[], &[("center", Float(220.0)), ("boost", Float(12.0))]),
        ("treble", &[], &[("boost", Float(12.0))]),
        ("chorus_flanger", &[("mix", Float(0.0))], &[("mix", Float(100.0))]),
        ("flanger", &[("mix", Float(0.0))], &[("mix", Float(100.0))]),
        ("phaser", &[("mix", Float(0.0))], &[("mix", Float(100.0))]),
        ("declicker", &[("threshold", Float(100.0))], &[("threshold", Float(1.0))]),
        ("dehummer", &[("gain", Float(0.0))], &[("gain", Float(-80.0))]),
        ("denoise", &[("amount", Float(0.0))], &[("amount", Float(100.0))]),
        ("dereverb", &[("amount", Float(0.0))], &[("amount", Float(100.0))]),
        ("speech_enhance", &[("mix", Float(0.0))], &[("mix", Float(100.0))]),
        ("convolution_reverb", &[("mix", Float(0.0))], &[("mix", Float(100.0))]),
        ("studio_reverb", &[("wet", Float(0.0))], &[("wet", Float(100.0))]),
        ("surround_reverb", &[("wet", Float(0.0))], &[("wet", Float(100.0))]),
        ("binauralizer", &[("mix", Float(0.0))], &[("mix", Float(100.0))]),
        ("distortion", &[("drive", Float(0.0))], &[("drive", Float(36.0))]),
        ("fill_left", &[], &[]),
        ("fill_right", &[], &[]),
        ("guitar_suite", &[], &[("distortion", Float(80.0))]),
        ("mastering", &[], &[("eq_mid", Float(-12.0))]),
        ("panner_ambisonics", &[], &[("pan", Float(180.0))]),
        ("vocal_enhancer", &[("mode", Choice(0))], &[("mode", Choice(2))]),
        ("stereo_expander", &[], &[("expand", Float(0.0))]),
        ("stereo_width", &[], &[("width", Float(0.0))]),
        ("pitch_shifter", &[], &[("semitones", Float(12.0))]),
        ("balance_a", &[], &[("balance", Float(100.0))]),
        ("mute", &[], &[("mute", Bool(true))]),
        ("volume_a", &[], &[("level", Float(-20.0))]),
        ("swap_channels", &[], &[]),
        ("invert_a", &[], &[]),
        ("loudness_radar", &[], &[("target", Float(-12.0))]),
        ("ducking", &[], &[("amount", Float(30.0))]),
    ];
    // Swap changes places the shape averages; Invert turns it upside down; the meter leaves the sound, and Ducking on a
    // clip has no track to listen to.
    const SAME: [&str; 4] = ["swap_channels", "invert_a", "loudness_radar", "ducking"];
    for def in filmcraft_project::effect_defs().iter().filter(|d| d.kind == filmcraft_project::EffectKind::Audio && !d.intrinsic) {
        assert!(rows.iter().any(|(id, ..)| *id == def.id), "no row for {}", def.id);
    }
    let dry = peaks(&trimmed(mixed));
    for (id, before, after) in &rows {
        let with = |values: &[(&str, ParamValue)]| {
            let mut e = effect(id, &[]);
            for (param, value) in values {
                e.param_mut(param).unwrap_or_else(|| panic!("{id} has no {param}")).value = value.clone();
            }
            let mut r = trimmed(mixed);
            clip(&mut r).effects.push(e);
            // what the Timeline draws: the source's peaks while the effects leave the level alone. The ones listed as
            // not showing are read through the effect whatever that says, so their row can fail.
            if SAME.contains(id) || shapes_sound(clip(&mut r)) { peaks(&r) } else { dry.clone() }
        };
        // an effect without a value of its own is switched on against the source
        let first = if before.is_empty() && after.is_empty() { dry.clone() } else { with(before) };
        let second = with(after);
        let off = first.iter().zip(&second).map(|(a, b)| (a.0 - b.0).abs().max((a.1 - b.1).abs())).fold(0.0f32, f32::max);
        // a mirrored shape is as high as it was
        let height = first.iter().zip(&second).map(|(a, b)| (a.0.abs().max(a.1) - b.0.abs().max(b.1)).abs()).fold(0.0f32, f32::max);
        if SAME.contains(id) {
            assert!(height < 0.02, "{id} is listed as not showing: {height}");
        } else {
            assert!(off > 0.02, "{id}: the wave does not show it ({off})");
        }
    }
}
