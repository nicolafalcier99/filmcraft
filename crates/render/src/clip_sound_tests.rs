//! The sound a clip's waveform is drawn from is the sound the mixer plays of the clip.

use filmcraft_project::{AudioChannels, EffectInstance, ParamValue, TrackItem, TrackKind, find_effect};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick, TimeRange};

use crate::audio_fx::shapes_sound;
use crate::clip_sound::{ClipSound, same_sound, sound_key};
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
fn volume_and_panning_do_not_shape_a_sound_and_other_effects_do() {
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
    let same: [(&str, Change); 5] = [
        ("moved", |it| it.start = seconds(7.0)),
        ("gain", |it| it.gain_db = -4.0),
        ("Volume", |it| it.effect_mut("volume").unwrap().param_mut("level").unwrap().value = ParamValue::Float(-20.0)),
        ("Volume switched off", |it| it.effect_mut("volume").unwrap().enabled = false),
        ("Panner", |it| it.effect_mut("panner").unwrap().param_mut("balance").unwrap().value = ParamValue::Float(50.0)),
    ];
    let other: [(&str, Change); 9] = [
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
}
