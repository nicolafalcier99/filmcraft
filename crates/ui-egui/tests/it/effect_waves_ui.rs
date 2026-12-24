//! Headless UI tests of waveforms that show a clip's sound after its audio effects (View ▸ Show Effects in Audio
//! Waveforms), on generated tones: what is painted, that it is what the mixer plays, and how many times a sound is read.
//!
//! With `FILMCRAFT_UI_SHOTS=<dir>` the tests also render the UI with wgpu and write PNGs there.

use crate::support::{Drive, Launch, builder, driver, egui_rect, save_shot, with_shots};
use filmcraft_engine::Session;
use filmcraft_project::{ClipId, TrackItem};
use filmcraft_time::TICKS_PER_SECOND;
use serde_json::{Value, json};

driver!(Driver);

const SR: usize = 48_000;

fn tone(i: usize, hz: f64) -> f32 {
    ((i as f64 * hz / SR as f64 * std::f64::consts::TAU).sin() * 0.5) as f32
}

fn ticks(seconds: f64) -> i64 {
    (seconds * TICKS_PER_SECOND as f64) as i64
}

/// The loudest of a list of peaks.
fn loudest(peaks: &[(f32, f32)]) -> f32 {
    peaks.iter().fold(0.0, |m, (lo, hi)| m.max(lo.abs()).max(hi.abs()))
}

impl Driver {
    /// An empty 25 fps sequence with a sound of `seconds`, sample `i` being `sound(i)`, imported; the sound's item.
    fn with_sound(dir: &tempfile::TempDir, seconds: f64, sound: impl Fn(usize) -> f32) -> (Self, Value) {
        Self::with_stereo(dir, seconds, |i| [sound(i); 2])
    }

    /// [`with_sound`](Self::with_sound), sample `i` of the left and right channel being `sound(i)`.
    fn with_stereo(dir: &tempfile::TempDir, seconds: f64, sound: impl Fn(usize) -> [f32; 2]) -> (Self, Value) {
        let path = dir.path().join("sound.wav");
        // both channels, sample by sample
        let samples: Vec<f32> = (0..(seconds * SR as f64) as usize).flat_map(sound).collect();
        std::fs::write(&path, filmcraft_engine::previews::write_wav_f32(&samples, SR as u32)).unwrap();
        let mut session = Session::default();
        session.execute("file.newSequence", json!({"fps": 25, "width": 640, "height": 360})).unwrap();
        let mut d = Self::open(session, with_shots(builder().with_size(egui::vec2(1600.0, 1100.0)).with_step_dt(1.0 / 60.0)));
        let item = d.exec("file.import", json!({"paths": [path]}))["items"][0].clone();
        d.ok("ui.set", json!({"timeline": {"audioTrackHeight": 120.0}}));
        (d, item)
    }

    /// Puts the sound on `track` at `at` seconds and gives its clip.
    fn place(&mut self, item: &Value, track: &str, at: f64) -> u64 {
        self.exec("timeline.place", json!({"item": item, "track": track, "time": ticks(at)}));
        self.frames(1);
        let seq = self.app().session.active_sequence().unwrap();
        seq.audio_tracks.iter().flat_map(|t| &t.items).filter(|it| it.start.0 == ticks(at)).map(|it| it.id.0).max().expect("the clip")
    }

    /// Shows `seconds` of the timeline from `start`, across most of the panel.
    fn view(&mut self, start: f64, seconds: f64) {
        self.ok("ui.set", json!({"timeline": {"pps": 700.0 / seconds, "scroll": start}}));
        self.frames(3);
    }

    fn apply(&mut self, clip: u64, effect: &str, params: &[(&str, f64)]) {
        self.exec("effects.apply", json!({"clips": [clip], "effect": effect}));
        for (param, value) in params {
            self.set(clip, effect, param, *value);
        }
    }

    fn set(&mut self, clip: u64, effect: &str, param: &str, value: f64) {
        self.exec("effects.setParam", json!({"clip": clip, "effect": effect, "param": param, "value": value}));
    }

    fn item(&self, clip: u64) -> TrackItem {
        self.harness.state().session.active_sequence().unwrap().find_item(ClipId(clip)).unwrap().1.clone()
    }

    fn jobs(&self) -> u64 {
        self.harness.state().tl.peaks.effect_jobs()
    }

    /// The peaks on show of `clip` after its effects.
    fn wave(&self, clip: u64) -> Option<Vec<(f32, f32)>> {
        self.harness.state().tl.peaks.effect_peaks(ClipId(clip)).map(|p| p.to_vec())
    }

    /// The waveform painted on `clip`: for each column its x from the clip's left edge, how high it is and where its
    /// middle lies, both as shares of the clip's height (the waveforms are centred).
    fn painted(&mut self, clip: u64) -> Vec<(f32, f32, f32)> {
        fn walk(shape: &egui::Shape, within: egui::Rect, out: &mut Vec<(f32, f32, f32)>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, within, out)),
                egui::Shape::Mesh(mesh) if mesh.vertices.len() > 20 => {
                    let columns = mesh.vertices.as_chunks::<2>().0.iter().map(|[a, b]| (a.pos, b.pos));
                    if columns.clone().all(|(a, b)| a.x == b.x && within.y_range().expand(1.0).contains(a.y) && within.y_range().expand(1.0).contains(b.y)) {
                        out.extend(
                            columns
                                .filter(|(a, _)| within.x_range().contains(a.x))
                                .map(|(a, b)| (a.x - within.left(), (b.y - a.y) / within.height(), (a.y + b.y) / 2.0 / within.height())),
                        );
                    }
                }
                _ => {}
            }
        }
        self.frames(1);
        let id = format!("timeline.clip.{clip}");
        let shown = self.element_rect(&id).unwrap_or_else(|| panic!("no {id}"));
        let within = egui_rect(shown);
        let mut out = Vec::new();
        self.harness.output().shapes.iter().for_each(|c| walk(&c.shape, within, &mut out));
        out
    }

    /// The highest painted column between the shares `from` and `to` of what is painted.
    fn height(&mut self, clip: u64, from: f32, to: f32) -> f32 {
        let columns = self.painted(clip);
        let n = columns.len() as f32;
        columns[(n * from) as usize..(n * to) as usize].iter().fold(0.0, |m, c| m.max(c.1))
    }

    /// [`height`](Self::height) of a wave that must be there: a clip with nothing painted would pass for a flat one.
    fn shown_height(&mut self, clip: u64) -> f32 {
        assert!(!self.painted(clip).is_empty(), "no wave is painted on {clip}");
        self.height(clip, 0.2, 0.8)
    }

    /// Changes the project in one step of the history.
    fn change(&mut self, change: impl FnOnce(&mut filmcraft_project::Project)) {
        let edit = |p: &mut filmcraft_project::Project, _: &mut _| {
            change(p);
            Ok(())
        };
        self.app().session.edit("Change", edit).unwrap();
    }

    /// The audio clips of the open sequence, from left to right.
    fn clips(&mut self) -> Vec<u64> {
        let mut clips: Vec<TrackItem> = self.app().session.active_sequence().unwrap().audio_tracks.iter().flat_map(|t| &t.items).cloned().collect();
        clips.sort_by_key(|it| it.start);
        clips.iter().map(|it| it.id.0).collect()
    }

    /// Gives `clips` of the open sequence the camera `angle`.
    fn switch(&mut self, clips: &[u64], angle: u32) {
        let sequence = self.app().session.state.active_sequence.unwrap();
        self.change(|p| {
            for it in p.sequence_mut(sequence).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items) {
                if clips.contains(&it.id.0) {
                    it.multicam = Some(filmcraft_project::multicam::MulticamSel { enabled: true, angle });
                }
            }
        });
    }

    /// A multi-camera source of a loud camera 1 and a quiet camera 2, and the two clips of it, of 2 s each, the sound
    /// being heard as `audio` says. Gives the source and the clips, which both play camera 1.
    fn two_cameras(dir: &tempfile::TempDir, audio: filmcraft_project::multicam::MulticamAudio) -> (Self, filmcraft_project::ItemId, Vec<u64>) {
        use filmcraft_project::TrackId;
        use filmcraft_project::multicam::{Camera, MulticamSource};
        let (mut d, item) = Self::with_sound(dir, 4.0, |i| tone(i, 440.0));
        let loud = d.place(&item, "A1", 0.0);
        let quiet = d.place(&item, "A2", 0.0);
        d.exec("timeline.select", json!({"clips": [loud, quiet]}));
        d.exec("clip.nest", json!({"name": "Cameras"}));
        let nest = d.app().session.active_sequence().unwrap().audio_tracks.iter().flat_map(|t| &t.items).next().expect("the nest").clone();
        d.exec("timeline.razor", json!({"clip": nest.id.0, "time": ticks(2.0)}));
        d.change(|p| {
            let source = p.sequence_mut(nest.item).unwrap();
            // a camera is an angle for its video track; the nest of two sounds has none, so these are only names
            let tracks: Vec<_> = source.audio_tracks.iter().map(|t| t.id).zip(900..).map(|(audio, video)| (TrackId(video), audio)).collect();
            for it in source.audio_tracks.get_mut(1).into_iter().flat_map(|t| &mut t.items) {
                it.gain_db = -18.0;
            }
            let camera = |(video, audio)| Camera { name: "camera".into(), video_track: Some(video), audio_tracks: vec![audio], enabled: true, source: None };
            source.multicam = Some(MulticamSource { cameras: tracks.into_iter().map(camera).collect(), audio, sync: String::new() });
        });
        let parts = d.clips();
        assert_eq!(parts.len(), 2, "the premise");
        d.switch(&parts, 0);
        (d, nest.item, parts)
    }

    /// How many peak lists are on show for the ways `item` is heard as a multi-camera source.
    fn lists(&mut self, item: filmcraft_project::ItemId) -> usize {
        (1..8).filter(|k| self.app().tl.peaks.get((item, *k)).is_some()).count()
    }

    /// How far the middles of the painted columns lie apart: the height of a line through samples.
    fn swing(&mut self, clip: u64) -> f32 {
        let (low, high) = self.painted(clip).iter().fold((f32::MAX, f32::MIN), |(l, h), c| (l.min(c.2), h.max(c.2)));
        (high - low).max(0.0)
    }

    /// Waits until nothing is waiting to be made for the clips on show: the change settled and its job ended.
    fn settle(&mut self) {
        self.frames(20);
        self.wait_until("the waves to be made", |d| d.harness.state().tl.peaks.effects_settled());
        self.frames(2);
    }
}

#[test]
fn a_low_pass_lowers_the_wave_of_a_high_tone_and_not_of_a_low_one() {
    for (hz, name) in [(8_000.0, "high"), (100.0, "low")] {
        let dir = tempfile::tempdir().unwrap();
        let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, hz));
        let clip = d.place(&item, "A1", 0.0);
        d.view(0.0, 5.0);
        d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.2);
        let dry = d.height(clip, 0.2, 0.8);
        assert_eq!(d.jobs(), 0, "a clip without effects sends no job");
        d.apply(clip, "lowpass", &[("cutoff", 600.0)]);
        d.wait_until("the wave after the effect", |d| d.wave(clip).is_some());
        d.settle();
        let wet = d.height(clip, 0.2, 0.8);
        if name == "low" {
            assert!((wet - dry).abs() < 0.03 * dry, "a 100 Hz tone passes: {dry} became {wet}");
            continue;
        }
        assert!(wet < 0.2 * dry, "an 8 kHz tone is nearly gone: {dry} became {wet}");
        // bypassed, on again, with the View switch off, and removed
        let at = d.item(clip).effects.iter().position(|e| e.effect == "lowpass").unwrap();
        d.exec("effects.toggleEnabled", json!({"clip": clip, "index": at}));
        assert!((d.height(clip, 0.2, 0.8) - dry).abs() < 1e-3, "bypassed");
        d.exec("effects.toggleEnabled", json!({"clip": clip, "index": at}));
        d.settle();
        assert!((d.height(clip, 0.2, 0.8) - wet).abs() < 1e-3, "on again");
        // the wave kept through the bypass is an ordinary old one again: it stays while the next value's is made
        d.set(clip, "lowpass", "cutoff", 650.0);
        let next = d.shown_height(clip);
        assert!(next < 0.2 * dry, "on the next frame after off, on and a new cutoff: {next} of {dry}");
        d.set(clip, "lowpass", "cutoff", 600.0);
        d.settle();
        d.menu("view.effectsInAudioWaveforms");
        assert!((d.height(clip, 0.2, 0.8) - dry).abs() < 1e-3, "View ▸ Show Effects in Audio Waveforms off");
        d.menu("view.effectsInAudioWaveforms");
        assert!((d.height(clip, 0.2, 0.8) - wet).abs() < 1e-3, "and on");
        d.exec("effects.remove", json!({"clip": clip, "index": at}));
        assert!((d.height(clip, 0.2, 0.8) - dry).abs() < 1e-3, "removed");
    }
}

/// A clip that plays one channel of its file (Breakout to Mono) shows that channel alone, at its own level and not
/// averaged with the channel it does not play, from the peaks and from the samples.
#[test]
fn a_clip_with_a_picked_channel_shows_that_channel_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_stereo(&dir, 4.0, |i| [tone(i, 1_000.0), 0.0]);
    let left = d.place(&item, "A1", 0.0);
    let right = d.place(&item, "A1", 5.0);
    d.view(0.0, 10.0);
    d.wait_until("the source's waveform", |d| d.height(left, 0.2, 0.8) > 0.1);
    let both = d.height(left, 0.2, 0.8);
    let sequence = d.app().session.state.active_sequence.unwrap();
    let pick = |p: &mut filmcraft_project::Project, _: &mut _| {
        for it in p.sequence_mut(sequence).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items) {
            it.source_channels = vec![u16::from(it.id.0 == right)];
        }
        Ok(())
    };
    d.app().session.edit("Audio Channels", pick).unwrap();
    d.wait_until("the left channel's waveform", |d| d.height(left, 0.2, 0.8) > 1.8 * both);
    let full = d.height(left, 0.2, 0.8);
    d.wait_until("the right channel's waveform", |d| !d.painted(right).is_empty());
    let flat = d.height(right, 0.2, 0.8);
    assert!(flat < 0.2 * both, "the right channel is silent: {flat}");
    d.view(1.0, 0.08);
    d.wait_until("the left channel's samples", |d| d.swing(left) > 0.8 * full);
}

/// The wave is the peaks of the sequence's mix at the clip, within a thousandth of full scale.
#[test]
fn the_wave_is_the_peaks_of_what_the_mixer_plays() {
    let dir = tempfile::tempdir().unwrap();
    // a tone that swells, over a hiss
    let (mut d, item) = Driver::with_sound(&dir, 6.0, |i| tone(i, 220.0) * ((i % 30_000) as f32 / 30_000.0) + tone(i * i % 48_000, 3_000.0) * 0.1);
    let clip = d.place(&item, "A1", 1.0);
    d.exec("timeline.trim", json!({"clip": clip, "edge": "in", "mode": "regular", "deltaFrames": 20}));
    d.apply(clip, "dynamics", &[("threshold", -30.0), ("ratio", 6.0)]);
    d.apply(clip, "studio_reverb", &[]);
    d.apply(clip, "hard_limiter", &[("max", -8.0)]);
    d.view(0.0, 8.0);
    d.settle();
    let wave = d.wave(clip).expect("a wave");
    let it = d.item(clip);
    let session = &d.app().session;
    let provider = session.media.provider(session.project.clone(), session.services.clone());
    let first = it.start.to_units_floor(SR as i64);
    let count = it.end().to_units_floor(SR as i64) - first;
    let played = filmcraft_render::audio::mix_sequence(&session.project, session.active_sequence().unwrap(), first, count as usize, &provider);
    assert_eq!(wave.len(), (count as usize).div_ceil(256), "the clip's length, no tail");
    assert!(loudest(&wave) > 0.05);
    for (k, (lo, hi)) in wave.iter().enumerate() {
        let of = |c: &Vec<f32>| c[k * 256..((k + 1) * 256).min(c.len())].iter().fold((0f32, 0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        let (l, r) = (of(&played.channels[0]), of(&played.channels[1]));
        let want = ((l.0 + r.0) / 2.0, (l.1 + r.1) / 2.0);
        assert!((lo - want.0).abs() < 1e-3 && (hi - want.1).abs() < 1e-3, "peak {k}: {:?}, played {want:?}", (lo, hi));
    }
}

/// A click stays where it is in the clip, whatever the clip's trim, speed and direction, through an effect that hands
/// its sound out late.
#[test]
fn a_click_stays_in_place_on_trimmed_reversed_and_retimed_clips() {
    for (speed, reverse, trim) in [(100, false, 0), (100, false, 15), (100, true, 15), (50, false, 0), (200, false, 15), (200, true, 0)] {
        let dir = tempfile::tempdir().unwrap();
        let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| if i / 960 == 65 { tone(i, 1_000.0) * 1.6 } else { 0.0 });
        let clip = d.place(&item, "A1", 1.0);
        if trim > 0 {
            d.exec("timeline.trim", json!({"clip": clip, "edge": "in", "mode": "regular", "deltaFrames": trim}));
        }
        if speed != 100 || reverse {
            d.exec("clip.speedDuration", json!({"clips": [clip], "speed": speed, "reverse": reverse, "ripple": false}));
        }
        d.view(0.0, 10.0);
        let click = |d: &mut Driver| {
            let columns = d.painted(clip);
            let top = columns.iter().fold(0.0f32, |m, c| m.max(c.1));
            let loud: Vec<f32> = columns.iter().filter(|c| c.1 > top / 2.0).map(|c| c.0).collect();
            (top, (loud[0] + loud[loud.len() - 1]) / 2.0)
        };
        d.wait_until("the source's waveform", |d| !d.painted(clip).is_empty() && click(d).0 > 0.3);
        let dry = click(&mut d);
        d.apply(clip, "fft_filter", &[]);
        d.apply(clip, "hard_limiter", &[("max", -12.0)]);
        d.settle();
        assert!(d.wave(clip).is_some(), "the premise: the wave is of the effects");
        let wet = click(&mut d);
        assert!(wet.0 > 0.1 && wet.0 < 0.7 * dry.0, "the limiter shows: {dry:?} became {wet:?}");
        assert!((wet.1 - dry.1).abs() <= 2.0, "speed {speed}, reversed {reverse}, trimmed {trim}: at {} without effects, {} with", dry.1, wet.1);
    }
}

#[test]
fn a_keyframed_effect_shows_along_the_clip() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 6_000.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.apply(clip, "lowpass", &[]);
    for (at, hz) in [(0.0, 18_000.0), (3.0, 200.0)] {
        d.exec("effects.setParam", json!({"clip": clip, "effect": "lowpass", "param": "cutoff", "value": hz, "keyframe": true, "time": ticks(at)}));
    }
    d.settle();
    let (start, end) = (d.height(clip, 0.05, 0.15), d.height(clip, 0.85, 0.95));
    assert!(start > 0.3 && end < 0.1, "open at the start ({start}), closed at the end ({end})");
}

/// A value dragged through many steps is read once, when it comes to rest; the wave before it stays on show meanwhile. A
/// drag of Volume reads nothing and shows at once.
#[test]
fn a_drag_of_a_value_makes_one_wave_and_a_drag_of_volume_none() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 2_000.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.apply(clip, "lowpass", &[("cutoff", 10_000.0)]);
    d.settle();
    let (jobs, before) = (d.jobs(), d.wave(clip).expect("a wave"));
    for step in 0..100 {
        d.set(clip, "lowpass", "cutoff", 10_000.0 - 98.0 * f64::from(step));
        d.frames(1);
        assert_eq!(d.wave(clip).as_ref(), Some(&before), "the wave stays on show");
    }
    assert_eq!(d.jobs(), jobs, "nothing is read while the value moves");
    d.settle();
    assert_eq!(d.jobs(), jobs + 1);
    let filtered = d.wave(clip).unwrap();
    assert!(loudest(&filtered[50..]) < 0.5 * loudest(&before[50..]));
    let high = d.height(clip, 0.2, 0.8);
    for step in 1..=30 {
        d.set(clip, "volume", "level", -0.4 * f64::from(step));
        let now = d.height(clip, 0.2, 0.8);
        let want = high * 10f32.powf(-0.4 * step as f32 / 20.0);
        assert!((now - want).abs() < 0.01 + 0.03 * want, "step {step}: {now}, not {want}");
    }
    d.settle();
    assert_eq!(d.jobs(), jobs + 1, "Volume reads no sound");
}

/// Only the clips in sight are read.
#[test]
fn a_clip_out_of_sight_is_not_read_until_it_is_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 2_000.0));
    d.view(0.0, 5.0);
    let near = d.place(&item, "A1", 0.0);
    let far = d.place(&item, "A1", 300.0);
    for clip in [near, far] {
        d.apply(clip, "distortion", &[]);
    }
    d.settle();
    assert!(d.wave(near).is_some() && d.wave(far).is_none());
    let jobs = d.jobs();
    d.view(299.0, 5.0);
    d.settle();
    assert!(d.wave(far).is_some(), "shown, it is read");
    assert_eq!(d.jobs(), jobs + 1);
}

/// Cut in two, both parts show the sound after the effect from the first frame on.
#[test]
fn both_parts_of_a_cut_clip_keep_the_wave() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 8_000.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.apply(clip, "lowpass", &[("cutoff", 600.0)]);
    d.settle();
    let wet = d.height(clip, 0.2, 0.8);
    d.exec("timeline.razor", json!({"clip": clip, "time": ticks(2.0)}));
    let parts: Vec<u64> = d.app().session.active_sequence().unwrap().audio_tracks.iter().flat_map(|t| &t.items).map(|it| it.id.0).collect();
    assert_eq!(parts.len(), 2);
    for part in parts {
        let now = d.height(part, 0.2, 0.8);
        assert!((now - wet).abs() < 0.05, "part {part}: {now}, not {wet}");
    }
}

/// Volume is drawn on top of a wave and makes no new one: a clip cut after a Volume change still lends its wave.
#[test]
fn a_clip_cut_after_a_volume_change_keeps_the_wave() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 240.0, |i| tone(i, 8_000.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 250.0);
    d.apply(clip, "lowpass", &[("cutoff", 600.0)]);
    d.settle();
    let made = d.jobs();
    d.set(clip, "volume", "level", -3.0);
    d.settle();
    assert_eq!(d.jobs(), made, "the premise: Volume makes no new wave");
    let wet = d.height(clip, 0.2, 0.8);
    d.exec("timeline.razor", json!({"clip": clip, "time": ticks(120.0)}));
    let parts: Vec<u64> = d.app().session.active_sequence().unwrap().audio_tracks.iter().flat_map(|t| &t.items).map(|it| it.id.0).collect();
    assert_eq!(parts.len(), 2);
    for part in parts {
        let now = d.height(part, 0.2, 0.8);
        assert!((now - wet).abs() < 0.05, "part {part}: {now}, not {wet}");
    }
}

/// Zoomed in until the samples themselves are drawn, the wave is still the sound after the effects, as high as its peaks
/// showed it, and the samples lie where the mixer plays them.
#[test]
fn at_a_close_zoom_the_samples_are_those_after_the_effects() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 6.0, |i| tone(i, 1_000.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 8.0);
    d.apply(clip, "lowpass", &[("cutoff", 500.0)]);
    d.settle();
    let far = d.height(clip, 0.4, 0.6);
    d.view(3.0, 0.08);
    // a line through the samples swings about the middle of the clip, where the peaks make a band that lies on it
    d.wait_until("the samples", |d| d.swing(clip) > 0.5 * far);
    let near = d.swing(clip);
    assert!((near - far).abs() < 0.15 * far, "as high as from afar: {near}, not {far}");
    d.menu("view.effectsInAudioWaveforms");
    d.wait_until("the source's samples", |d| d.swing(clip) > 2.0 * far);
    d.menu("view.effectsInAudioWaveforms");
    assert!((d.swing(clip) - near).abs() < 1e-3, "and back");
}

/// A clip replaced by another item gets that item's wave, also after Generate Audio Waveform read the item again.
#[test]
fn a_replaced_clip_gets_the_wave_of_its_new_item() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 100.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.apply(clip, "lowpass", &[("cutoff", 600.0)]);
    d.settle();
    assert!(loudest(&d.wave(clip).unwrap()) > 0.4, "the premise: a low tone passes");
    let high = dir.path().join("high.wav");
    let samples: Vec<f32> = (0..4 * SR).map(|i| tone(i, 8_000.0)).flat_map(|v| [v, v]).collect();
    std::fs::write(&high, filmcraft_engine::previews::write_wav_f32(&samples, SR as u32)).unwrap();
    let other = d.exec("file.import", json!({"paths": [high]}))["items"][0].clone();
    d.exec("clip.replaceFromBin", json!({"clips": [clip], "item": other}));
    assert_eq!(json!(d.item(clip).item.0), other, "the premise");
    d.settle();
    let first = d.wave(clip).expect("a wave of the new item");
    assert!(loudest(&first[50..]) < 0.1, "a high one does not");
    d.exec("clip.generateAudioWaveform", json!({"items": [other]}));
    d.settle();
    assert_eq!(d.wave(clip), Some(first), "made again");
}

/// After Replace Footage, which keeps the item, the wave of the old file is not painted while the new one is made.
#[test]
fn replaced_footage_does_not_keep_the_wave_of_the_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 100.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.apply(clip, "lowpass", &[("cutoff", 600.0)]);
    d.settle();
    let old = d.height(clip, 0.2, 0.8);
    assert!(old > 0.2, "the premise: a low tone passes");
    let quiet = dir.path().join("quiet.wav");
    let samples: Vec<f32> = (0..4 * SR).map(|i| tone(i, 100.0) * 0.1).flat_map(|v| [v, v]).collect();
    std::fs::write(&quiet, filmcraft_engine::previews::write_wav_f32(&samples, SR as u32)).unwrap();
    d.exec("media.replaceFootage", json!({"item": item, "path": quiet}));
    // well within the time a change is waited out before the new wave is made
    for pass in 0..5 {
        let now = d.height(clip, 0.2, 0.8);
        assert!(now < 0.5 * old, "pass {pass}: {now} is still the old file's wave ({old})");
    }
    d.settle();
    assert!(loudest(&d.wave(clip).expect("a wave of the new file")) < 0.1);
}

/// An edit inside a nested sequence makes one new wave of the nest's clip.
#[test]
fn an_edit_inside_a_nest_makes_one_new_wave() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 100.0));
    let inner = d.place(&item, "A1", 0.0);
    d.exec("timeline.select", json!({"clips": [inner]}));
    d.exec("clip.nest", json!({"name": "Inner"}));
    let nest = d.app().session.active_sequence().unwrap().audio_tracks.iter().flat_map(|t| &t.items).next().expect("the nest").clone();
    d.view(0.0, 5.0);
    d.apply(nest.id.0, "lowpass", &[("cutoff", 600.0)]);
    d.settle();
    let (jobs, before) = (d.jobs(), loudest(&d.wave(nest.id.0).unwrap()));
    let edit = |p: &mut filmcraft_project::Project, _: &mut _| {
        p.sequence_mut(nest.item).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items).for_each(|it| it.gain_db = -12.0);
        Ok(())
    };
    d.app().session.edit("Audio Gain", edit).unwrap();
    d.settle();
    assert_eq!(d.jobs(), jobs + 1);
    assert!(loudest(&d.wave(nest.id.0).unwrap()) < 0.5 * before, "quieter");
}

/// The switch is on at first and in a set-up saved before it was there, and one that was turned off stays off.
#[test]
fn the_switch_is_kept_and_on_in_older_settings() {
    use filmcraft_ui_egui::state::TimelineSetup;
    let mut d = Driver::demo();
    let checked = |d: &mut Driver| {
        let menus = d.ok("ui.menu.list", json!({}));
        let entry = menus.as_array().unwrap().iter().find(|m| m["id"] == "view.effectsInAudioWaveforms").expect("in the menus").clone();
        assert_eq!(entry["path"], json!(["View"]));
        entry["checked"].clone()
    };
    assert_eq!(checked(&mut d), true);
    d.menu("view.effectsInAudioWaveforms");
    assert_eq!(checked(&mut d), false);
    let ui = &d.app().ui;
    let off = TimelineSetup::of(&ui.timeline, &ui.extras);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(TimelineSetup::FILE);
    off.save(&path).unwrap();
    let shown = |setup: TimelineSetup| {
        let (mut view, mut extras) = Default::default();
        setup.show(&mut view, &mut extras);
        extras.effects_in_waveforms
    };
    assert!(!shown(TimelineSetup::load(&path)), "off stays off");
    let mut older: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(older.as_object_mut().unwrap().remove("effectsInWaveforms").is_some(), "the premise: it is in the file");
    std::fs::write(&path, older.to_string()).unwrap();
    assert!(shown(TimelineSetup::load(&path)), "an older file has it on");
}

/// Pictures of a clip dry, with a low-pass and with a compressor, at three zooms.
#[test]
fn pictures_of_a_clip_with_and_without_effects() {
    if crate::support::shots_dir().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // a voice-like sound: words of a low tone with a bright one over them, louder and quieter
    let word = |i: usize| ((i as f32 / 9_000.0).sin().max(0.0)) * (0.25 + 0.75 * ((i / 56_549) % 3) as f32 / 2.0);
    let (mut d, item) = Driver::with_sound(&dir, 12.0, |i| word(i) * (tone(i, 180.0) * 0.8 + tone(i, 5_000.0) * 1.0));
    let clip = d.place(&item, "A1", 0.0);
    for (name, effect, params) in [
        ("1-dry", None, vec![]),
        ("2-low-pass", Some("lowpass"), vec![("cutoff", 500.0)]),
        ("3-compressor", Some("dynamics"), vec![("threshold", -24.0), ("ratio", 4.0)]),
    ] {
        if let Some(effect) = effect {
            d.apply(clip, effect, &params);
        }
        for (zoom, start, seconds) in [("whole", 0.0, 13.0), ("close", 2.65, 0.05)] {
            d.view(start, seconds);
            d.settle();
            save_shot(&mut d, 30, &format!("{name}-{zoom}.png"));
        }
        if let Some(effect) = effect {
            let at = d.item(clip).effects.iter().position(|e| e.effect == effect).unwrap();
            d.exec("effects.remove", json!({"clip": clip, "index": at}));
        }
    }
}

/// A drag of the Volume effect's Level shows on the wave with every step, before a new wave is made, and the new one is as
/// high; also from almost silent back up.
#[test]
fn a_level_drag_shows_on_the_wave_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 440.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.2);
    let dry = d.height(clip, 0.2, 0.8);
    d.apply(clip, "volume_a", &[]);
    d.settle();
    for db in [-6.0, -80.0, -12.0] {
        let jobs = d.jobs();
        d.set(clip, "volume_a", "level", db);
        let (live, want) = (d.height(clip, 0.2, 0.8), dry * 10f32.powf(db as f32 / 20.0));
        assert_eq!(d.jobs(), jobs, "no new wave yet");
        assert!((live - want).abs() < 0.02, "{db} dB: {live}, not {want}");
        d.settle();
        let made = d.height(clip, 0.2, 0.8);
        assert!((made - live).abs() < 0.02, "{db} dB: the new wave is {made}, the live one was {live}");
    }
}

impl Driver {
    /// The highest painted column of the whole clip, and how many there are.
    fn top(&mut self, clip: u64) -> (f32, usize) {
        let columns = self.painted(clip);
        (columns.iter().fold(0.0, |m, c| m.max(c.1)), columns.len())
    }

    /// Trims `edge` of `clip` to be `frames` longer (shorter when negative).
    fn lengthen(&mut self, clip: u64, edge: &str, frames: i64) {
        let delta = if edge == "in" { -frames } else { frames };
        self.exec("timeline.trim", json!({"clip": clip, "edge": edge, "mode": "regular", "deltaFrames": delta}));
    }

    /// Presses `edge` of `clip`, pulls it `seconds` outwards and holds the button.
    fn hold_edge(&mut self, clip: u64, edge: &str, seconds: f32, pps: f32) -> egui::Pos2 {
        let r = egui_rect(self.element_rect(&format!("timeline.clip.{clip}")).expect("the clip"));
        let (from, by) = if edge == "in" { (r.left() + 2.0, -seconds * pps) } else { (r.right() - 2.0, seconds * pps) };
        let from = egui::pos2(from, r.top() + 8.0);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.harness.input_mut().events.push(egui::Event::PointerMoved(from));
        self.frames(2);
        self.harness.input_mut().events.push(button(from, true));
        self.frames(1);
        let mut to = from;
        for step in 1..=10 {
            to = from + egui::vec2(by * step as f32 / 10.0, 0.0);
            self.harness.input_mut().events.push(egui::Event::PointerMoved(to));
            self.frames(1);
        }
        to
    }

    fn let_go(&mut self, pos: egui::Pos2) {
        let release = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() };
        self.harness.input_mut().events.push(release);
        self.frames(2);
    }
}

/// A clip made longer at either edge never shows the newly shown part at its source's level: not while the edge is
/// dragged, not after the release while the new wave is made; also reversed and at another speed, and further than the
/// sound that is read in advance.
#[test]
fn the_newly_shown_part_of_a_longer_clip_shows_the_effects() {
    for (speed, reverse) in [(100, false), (100, true), (200, false)] {
        let dir = tempfile::tempdir().unwrap();
        let (mut d, item) = Driver::with_sound(&dir, 30.0, |i| tone(i, 8_000.0));
        let clip = d.place(&item, "A1", 2.0);
        d.view(0.0, 35.0);
        d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.2);
        let dry = d.top(clip).0;
        if speed != 100 || reverse {
            d.exec("clip.speedDuration", json!({"clips": [clip], "speed": speed, "reverse": reverse, "ripple": false}));
        }
        // the middle of the media, with more on both sides than is read in advance
        let cut = if speed == 200 { 150 } else { 300 };
        d.lengthen(clip, "in", -cut);
        d.lengthen(clip, "out", -(if speed == 200 { 160 } else { 370 }));
        d.apply(clip, "lowpass", &[("cutoff", 600.0)]);
        d.settle();
        let pps = 700.0 / 35.0;
        for edge in ["in", "out"] {
            for seconds in [2.0, 4.0] {
                let (wet, short) = d.top(clip);
                assert!(wet < 0.2 * dry, "the premise: {wet} of {dry}");
                let at = d.hold_edge(clip, edge, seconds, pps);
                let (held, long) = d.top(clip);
                assert!(long > short + 20, "the premise: the drag shows a longer clip, {short} to {long} columns");
                assert!(held < 0.2 * dry, "{edge} dragged {seconds} s (speed {speed}, reversed {reverse}): {held} of {dry}");
                d.let_go(at);
                let released = d.top(clip).0;
                assert!(released < 0.2 * dry, "{edge} released (speed {speed}, reversed {reverse}): {released} of {dry}");
                d.settle();
            }
        }
        // by a command, past what was read in advance
        d.lengthen(clip, "in", -50);
        d.lengthen(clip, "out", -50);
        d.settle();
        d.lengthen(clip, "in", if speed == 200 { 130 } else { 260 });
        let now = d.top(clip).0;
        assert!(now < 0.2 * dry, "far longer (speed {speed}, reversed {reverse}): {now} of {dry}");
    }
}

/// The sound next to a clip is read in advance, so what a drag shows of it is what will be played, also where it is
/// much louder than the clip and an effect holds it down; and a trim is read at once, without the wait of a value drag.
#[test]
fn a_drag_shows_the_sound_next_to_the_clip_as_it_will_play() {
    let dir = tempfile::tempdir().unwrap();
    // loud, then 2 s quiet, then loud
    let (mut d, item) = Driver::with_sound(&dir, 12.0, |i| tone(i, 440.0) * if (5 * SR..7 * SR).contains(&i) { 0.2 } else { 1.6 });
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 14.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.0, 0.3) > 0.2);
    d.lengthen(clip, "in", -125);
    d.lengthen(clip, "out", -125);
    d.apply(clip, "hard_limiter", &[("max", -18.0)]);
    d.settle();
    let pps = 700.0 / 14.0;
    for edge in ["in", "out"] {
        let at = d.hold_edge(clip, edge, 2.0, pps);
        let held = d.top(clip).0;
        let jobs = d.jobs();
        d.let_go(at);
        assert_eq!(d.jobs(), jobs + 1, "a trim is read at once");
        d.settle();
        let made = d.top(clip).0;
        assert!((held - made).abs() < 0.1 * made, "{edge}: {held} while dragged, {made} once read");
    }
}

/// A long clip cut in two: the longer part has no wave of its own for a while, and keeps showing the effects after the
/// shorter part's new wave replaced the one they shared, also when it is made longer in that time.
#[test]
fn the_long_part_of_a_cut_clip_never_shows_the_level_of_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 200.0, |i| tone(i, 8_000.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 160.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.2);
    let dry = d.top(clip).0;
    // 120 s of the 200 s, so that there is sound to pull out past its end
    d.lengthen(clip, "out", -2_000);
    d.apply(clip, "lowpass", &[("cutoff", 600.0)]);
    d.settle();
    d.exec("timeline.razor", json!({"clip": clip, "time": ticks(10.0)}));
    let parts =
        |d: &mut Driver| -> Vec<u64> { d.app().session.active_sequence().unwrap().audio_tracks.iter().flat_map(|t| &t.items).map(|it| it.id.0).collect() };
    let right = parts(&mut d).into_iter().find(|id| *id != clip).expect("the right part");
    let check = |d: &mut Driver, when: &str| {
        let now = d.top(right).0;
        assert!(now < 0.2 * dry, "{when}: {now} of {dry}");
    };
    let mut frames = 0;
    while d.wave(clip).is_none_or(|wave| wave.len() > 3_000) {
        check(&mut d, "while the short part is read");
        frames += 1;
        assert!(frames < 2_000, "the short part's wave was not made");
    }
    for frame in 0..5 {
        check(&mut d, &format!("frame {frame} after the short part's wave"));
    }
    assert!(!d.harness.state().tl.peaks.effects_settled(), "the premise: the long part is still being read");
    // shorter and longer again at the cut, and 30 s past the end of the clip it was cut from
    for (edge, by) in [("in", -50), ("in", 25), ("out", 750)] {
        d.lengthen(right, edge, by);
        for frame in 0..3 {
            check(&mut d, &format!("{edge} by {by}, frame {frame}"));
        }
    }
    d.settle();
    check(&mut d, "once read");
}

/// Clip ▸ Remix plays the media's pieces in another order: the wave shows them as they play, with no other effect on
/// the clip.
#[test]
fn a_remixed_clip_shows_the_remixed_sound() {
    use filmcraft_render::remix::{Remix, TickPiece};
    use filmcraft_time::Tick;
    let dir = tempfile::tempdir().unwrap();
    // 2 s loud, then 2 s silent
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| if i < 2 * SR { tone(i, 440.0) } else { 0.0 });
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.05, 0.4) > 0.3);
    // the two halves change places
    let sequence = d.app().session.state.active_sequence.unwrap();
    let swap = |p: &mut filmcraft_project::Project, _: &mut _| {
        let half = Tick(ticks(2.0));
        let remix = Remix {
            target: Tick(ticks(4.0)),
            segments: 50.0,
            variations: 50.0,
            original: Tick(ticks(4.0)),
            xfade: Tick(0),
            pieces: vec![TickPiece { src: half, len: half }, TickPiece { src: Tick(0), len: half }],
        };
        for it in p.sequence_mut(sequence).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items) {
            remix.clone().store(it);
        }
        Ok(())
    };
    d.app().session.edit("Remix", swap).unwrap();
    d.settle();
    let (first, last) = (d.height(clip, 0.05, 0.4), d.height(clip, 0.6, 0.95));
    assert!(first < 0.05 && last > 0.3, "silent first, loud last: {first} then {last}");
    save_shot(&mut d, 30, "remix-shown.png");
    // the source as it is, which is what was drawn before
    d.menu("view.effectsInAudioWaveforms");
    save_shot(&mut d, 30, "remix-source.png");
}

/// The two halves of the first 4 s of the clips' media change places (Clip ▸ Remix).
fn swap_halves(d: &mut Driver) {
    use filmcraft_render::remix::{Remix, TickPiece};
    use filmcraft_time::Tick;
    let sequence = d.app().session.state.active_sequence.unwrap();
    d.change(|p| {
        let half = Tick(ticks(2.0));
        let remix = Remix {
            target: Tick(ticks(4.0)),
            segments: 50.0,
            variations: 50.0,
            original: Tick(ticks(4.0)),
            xfade: Tick(0),
            pieces: vec![TickPiece { src: half, len: half }, TickPiece { src: Tick(0), len: half }],
        };
        for it in p.sequence_mut(sequence).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items) {
            remix.clone().store(it);
        }
    });
}

/// A remixed clip of 4 s: 2 s of silence, then 2 s of a tone, from media that goes on loud past them.
fn remixed(dir: &tempfile::TempDir) -> (Driver, u64) {
    let (mut d, item) = Driver::with_sound(dir, 8.0, |i| if (2 * SR..4 * SR).contains(&i) { 0.0 } else { tone(i, 440.0) });
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 7.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.05, 0.2) > 0.3);
    d.lengthen(clip, "out", -100);
    swap_halves(&mut d);
    d.settle();
    (d, clip)
}

/// Past the end of its plan a remixed clip plays silence: so the part a longer Out edge adds is flat, while it is
/// dragged as once it is made.
#[test]
fn a_remixed_clip_made_longer_is_silent_past_its_plan() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, clip) = remixed(&dir);
    let columns = d.top(clip).1;
    let at = d.hold_edge(clip, "out", 2.0, 100.0);
    assert!(d.top(clip).1 > columns + 20, "the premise: the drag shows a longer clip");
    let held = d.height(clip, 0.75, 0.95);
    assert!(held < 0.05, "while dragged: {held}");
    d.let_go(at);
    d.settle();
    let made = d.height(clip, 0.75, 0.95);
    assert!(made < 0.05, "once made: {made}");

    // trimmed shorter and pulled longer again, it plays the rest of its plan: the tone, while dragged as once made
    let dir = tempfile::tempdir().unwrap();
    let (mut d, clip) = remixed(&dir);
    d.lengthen(clip, "out", -25);
    d.settle();
    let at = d.hold_edge(clip, "out", 1.0, 100.0);
    let held = d.height(clip, 0.8, 0.95);
    assert!(held > 0.3, "the rest of the plan, while dragged: {held}");
    d.let_go(at);
    d.settle();
    let made = d.height(clip, 0.8, 0.95);
    assert!(made > 0.3, "the rest of the plan, once made: {made}");
}

/// Back at neutral a clip draws its source, and the next change does not bring back the wave from before that.
#[test]
fn a_change_after_neutral_does_not_show_an_earlier_wave() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_stereo(&dir, 4.0, |i| [tone(i, 440.0), 0.0]);
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.2);
    let dry = d.shown_height(clip);
    // all to the silent side
    d.set(clip, "panner", "balance", 100.0);
    d.settle();
    let flat = d.shown_height(clip);
    assert!(flat < 0.1 * dry, "the premise: {flat} of {dry}");
    d.set(clip, "panner", "balance", 0.0);
    d.frames(1);
    d.set(clip, "panner", "balance", -5.0);
    let next = d.shown_height(clip);
    assert!(next > 0.8 * dry, "on the next frame: {next} of {dry}");
    // back at the setting the kept wave is of, it is there at once
    d.set(clip, "panner", "balance", 100.0);
    let again = d.shown_height(clip);
    assert!(again < 0.1 * dry, "{again} of {dry}");
    // and it is the old wave of the next value, as any other
    d.set(clip, "panner", "balance", 95.0);
    let next = d.shown_height(clip);
    assert!(next < 0.1 * dry, "on the next frame: {next} of {dry}");
}

/// A part cut from a remixed clip, or a trimmed one, plays the plan from its own start.
#[test]
fn a_cut_or_trimmed_remixed_clip_shows_its_plan_from_its_start() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, clip) = remixed(&dir);
    d.lengthen(clip, "in", -25);
    d.settle();
    let (first, last) = (d.height(clip, 0.4, 0.6), d.height(clip, 0.75, 0.95));
    assert!(first < 0.05 && last > 0.3, "trimmed: {first} then {last}");

    let dir = tempfile::tempdir().unwrap();
    let (mut d, clip) = remixed(&dir);
    d.exec("timeline.razor", json!({"clip": clip, "time": ticks(1.0)}));
    let right = d.clips()[1];
    d.settle();
    assert!(d.shown_height(clip) < 0.05, "the left part is silent");
    let (first, last) = (d.height(right, 0.05, 0.6), d.height(right, 0.75, 0.95));
    assert!(first < 0.05 && last > 0.3, "the right part: {first} then {last}");
}

/// The clip's Channel Volume and Panner are heard, so the wave shows them, each channel's own.
#[test]
fn the_clips_channel_volume_and_panner_show_on_the_wave() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_stereo(&dir, 4.0, |i| [tone(i, 440.0), 0.0]);
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.1);
    let dry = d.height(clip, 0.2, 0.8);
    // turned to the silent side, and back
    d.set(clip, "panner", "balance", 100.0);
    d.settle();
    let away = d.shown_height(clip);
    assert!(away < 0.1 * dry, "the only sound is panned out: {away} of {dry}");
    save_shot(&mut d, 30, "panner-right.png");
    d.set(clip, "panner", "balance", 0.0);
    d.settle();
    assert!((d.height(clip, 0.2, 0.8) - dry).abs() < 1e-3, "and back");
    save_shot(&mut d, 30, "panner-middle.png");
    for (side, falls) in [("right", false), ("left", true)] {
        d.set(clip, "channel_volume", side, -60.0);
        d.settle();
        let now = d.height(clip, 0.2, 0.8);
        assert_eq!(now < 0.1 * dry, falls, "Channel Volume {side} at -60 dB: {now} of {dry}");
    }
    d.menu("view.effectsInAudioWaveforms");
    assert!((d.height(clip, 0.2, 0.8) - dry).abs() < 1e-3, "View ▸ Show Effects in Audio Waveforms off");
}

/// The Balance and ambisonics panner effects move the sound between the channels and out of them: alone on a clip they
/// show as they do beside other effects.
#[test]
fn a_balance_effect_alone_shows_on_the_wave() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_stereo(&dir, 4.0, |i| [tone(i, 440.0), 0.0]);
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.1);
    let dry = d.height(clip, 0.2, 0.8);
    d.apply(clip, "panner_ambisonics", &[("pan", 180.0)]);
    d.settle();
    let behind = d.shown_height(clip);
    assert!(behind < 0.9 * dry, "behind the listener it is quieter: {behind} of {dry}");
    d.exec("effects.remove", json!({"clip": clip, "index": d.item(clip).effects.len() - 1}));
    d.apply(clip, "balance_a", &[("balance", 100.0)]);
    d.settle();
    let away = d.shown_height(clip);
    assert!(away < 0.1 * dry, "the only sound is balanced out: {away} of {dry}");
}

/// A clip muted in Essential Sound is silent, and its wave flat.
#[test]
fn a_clip_muted_in_essential_sound_is_flat() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 440.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.2);
    let dry = d.height(clip, 0.2, 0.8);
    d.exec("essentialSound.setType", json!({"clips": [clip], "type": "dialogue"}));
    d.exec("essentialSound.set", json!({"clips": [clip], "key": "mute", "value": true}));
    let muted = d.shown_height(clip);
    save_shot(&mut d, 30, "essential-muted.png");
    assert!(muted < 0.05 * dry, "nothing is heard: {muted} of {dry}");
    d.exec("essentialSound.set", json!({"clips": [clip], "key": "mute", "value": false}));
    assert!((d.height(clip, 0.2, 0.8) - dry).abs() < 1e-3);
}

/// Boost Quiet Audio Waveforms brings a quiet recording up, and leaves what the effects then do to it visible.
#[test]
fn a_level_effect_shows_with_quiet_waveforms_boosted() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 440.0));
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.2);
    d.menu("view.boostQuietWaveforms");
    d.apply(clip, "amplify", &[]);
    d.settle();
    let before = d.height(clip, 0.2, 0.8);
    save_shot(&mut d, 30, "boost-amplify-flat.png");
    d.set(clip, "amplify", "gain", -6.0);
    d.settle();
    let after = d.height(clip, 0.2, 0.8);
    save_shot(&mut d, 30, "boost-amplify-down.png");
    assert!(after < 0.6 * before && after > 0.4 * before, "6 dB down is half as high: {after} of {before}");
}

/// A quiet recording raised by an effect keeps its shape with Boost Quiet Audio Waveforms on: the boost does not push
/// what the effect made of it past full height.
#[test]
fn a_raised_quiet_clip_is_not_boosted_into_a_block() {
    let dir = tempfile::tempdir().unwrap();
    // quiet, and half as loud again in its second half
    let (mut d, item) = Driver::with_sound(&dir, 4.0, |i| tone(i, 440.0) * if i < 2 * SR { 0.5 } else { 0.25 });
    let clip = d.place(&item, "A1", 0.0);
    d.view(0.0, 5.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.1, 0.4) > 0.1);
    d.menu("view.boostQuietWaveforms");
    d.apply(clip, "amplify", &[]);
    d.settle();
    let heights = |d: &mut Driver| (d.height(clip, 0.1, 0.4), d.height(clip, 0.6, 0.9));
    let check = |d: &mut Driver, when: &str| {
        let (loud, quiet) = heights(d);
        assert!(loud > 0.8 && quiet < 0.92 * loud, "{when}: {loud} then {quiet}");
    };
    // while the older wave is shown with the new level put on it, and with the new one
    d.set(clip, "amplify", "gain", 12.0);
    check(&mut d, "before the new wave");
    d.settle();
    check(&mut d, "with the new wave");
}

/// Two clips of one multi-camera source that switches audio play different cameras, and show them.
#[test]
fn clips_of_a_multi_camera_source_show_the_camera_they_play() {
    use filmcraft_project::multicam::MulticamAudio;
    let dir = tempfile::tempdir().unwrap();
    let (mut d, source, parts) = Driver::two_cameras(&dir, MulticamAudio::SwitchAudio);
    d.view(0.0, 5.0);
    d.wait_until("both waveforms", |d| parts.iter().all(|p| d.height(*p, 0.2, 0.8) > 0.3));
    // to a camera not heard yet: the clip is never blank, and its wave becomes the new camera's
    d.switch(&parts[1..], 1);
    let held = d.shown_height(parts[1]);
    assert!(held > 0.03, "right after the switch: {held}");
    let heights = |d: &mut Driver| (d.height(parts[0], 0.2, 0.8), d.height(parts[1], 0.2, 0.8));
    d.wait_until("the quiet camera's waveform", |d| {
        let (first, second) = heights(d);
        first > 0.3 && second > 0.03 && second < 0.3 * first
    });
    let first = heights(&mut d).0;
    save_shot(&mut d, 30, "multicam-switch-audio.png");
    // close up, where the samples are drawn
    d.view(3.0, 0.08);
    d.wait_until("the quiet camera's samples", |d| d.swing(parts[1]) > 0.03 && d.swing(parts[1]) < 0.3 * first);
    // with all cameras heard, both show both
    d.view(0.0, 5.0);
    d.change(|p| p.sequence_mut(source).unwrap().multicam.as_mut().unwrap().audio = MulticamAudio::AllCameras);
    d.wait_until("both cameras in both", |d| {
        let (first, second) = heights(d);
        second > 0.3 && (first - second).abs() < 0.02
    });
    // and with an effect on a clip, a change of the source's audio setting makes a new wave
    d.apply(parts[1], "lowpass", &[("cutoff", 5_000.0)]);
    d.settle();
    let both = d.height(parts[1], 0.2, 0.8);
    d.change(|p| p.sequence_mut(source).unwrap().multicam.as_mut().unwrap().audio = MulticamAudio::SwitchAudio);
    d.settle();
    let one = d.shown_height(parts[1]);
    assert!(one < 0.5 * both, "camera 2 alone: {one} of {both}");
}

/// A source that plays its first camera or all of them sounds the same whichever angle a clip shows: switching it keeps
/// the wave on show and reads the source's peak list no second time, also for a part cut to another camera. (A clip with
/// effects makes its wave again, while the old one stays on show.)
#[test]
fn switching_the_camera_of_a_source_that_keeps_its_sound_keeps_the_wave() {
    use filmcraft_project::multicam::MulticamAudio;
    for audio in [MulticamAudio::Camera1, MulticamAudio::AllCameras] {
        let dir = tempfile::tempdir().unwrap();
        let (mut d, source, parts) = Driver::two_cameras(&dir, audio);
        d.view(0.0, 5.0);
        d.wait_until("both waveforms", |d| parts.iter().all(|p| d.height(*p, 0.2, 0.8) > 0.3));
        let before = d.height(parts[1], 0.2, 0.8);
        d.switch(&parts[1..], 1);
        assert_eq!(d.shown_height(parts[1]), before, "{audio:?}: on the next frame");
        d.settle();
        assert_eq!(d.lists(source), 1, "{audio:?}: one list for every angle");
        // a part cut off and given another camera starts with the wave it was cut from
        d.apply(parts[0], "lowpass", &[("cutoff", 100.0)]);
        d.settle();
        let wet = d.shown_height(parts[0]);
        assert!(wet < 0.8 * before, "the premise: the low-pass shows: {wet} of {before}");
        d.app().session.execute("timeline.razor", json!({"clip": parts[0], "time": ticks(1.0)})).unwrap();
        let right = d.clips()[1];
        d.switch(&[right], 1);
        let now = d.shown_height(right);
        assert!((now - wet).abs() < 0.05, "{audio:?}: the part cut to camera 2: {now}, not {wet}");
    }
}

/// A change inside a source reaches the clip of each camera, also one out of view while the other's new wave is made,
/// and so does a change of the tracks a camera has.
#[test]
fn a_change_inside_a_source_reaches_the_camera_out_of_view() {
    use filmcraft_project::multicam::MulticamAudio;
    let dir = tempfile::tempdir().unwrap();
    let (mut d, source, parts) = Driver::two_cameras(&dir, MulticamAudio::SwitchAudio);
    d.switch(&parts[1..], 1);
    // the second clip far off, so that each can be shown alone at a zoom that still draws the peak lists
    let sequence = d.app().session.state.active_sequence.unwrap();
    d.change(|p| {
        for it in p.sequence_mut(sequence).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items) {
            if it.id.0 == parts[1] {
                it.start = filmcraft_time::Tick(ticks(30.0));
            }
        }
    });
    d.view(0.0, 5.0);
    d.wait_until("camera 1's waveform", |d| d.height(parts[0], 0.2, 0.8) > 0.3);
    let first = d.height(parts[0], 0.2, 0.8);
    d.view(29.0, 5.0);
    d.wait_until("camera 2's waveform", |d| (0.03..0.2).contains(&d.height(parts[1], 0.2, 0.8)));
    let second = d.height(parts[1], 0.2, 0.8);
    d.view(0.0, 5.0);
    d.change(|p| {
        p.sequence_mut(source).unwrap().audio_tracks.iter_mut().flat_map(|t| &mut t.items).for_each(|it| it.gain_db -= 12.0);
    });
    d.wait_until("camera 1's new waveform", |d| d.height(parts[0], 0.2, 0.8) < 0.8 * first);
    d.view(29.0, 5.0);
    d.wait_until("camera 2's new waveform", |d| {
        let now = d.height(parts[1], 0.2, 0.8);
        now > 0.0 && now < 0.6 * second
    });
    // camera 2 takes camera 1's track, the source's audio setting as it was
    let quiet = d.height(parts[1], 0.2, 0.8);
    d.change(|p| {
        let cameras = &mut p.sequence_mut(source).unwrap().multicam.as_mut().unwrap().cameras;
        let tracks = cameras[0].audio_tracks.clone();
        cameras[1].audio_tracks = tracks;
    });
    d.wait_until("the other track's waveform", |d| d.height(parts[1], 0.2, 0.8) > 2.0 * quiet);
}

/// A wave settled after a low-pass on a high tone: the clip, its height dry and wet, and where the effect stands.
fn low_passed(dir: &tempfile::TempDir) -> (Driver, u64, f32, f32, usize) {
    let (mut d, item) = Driver::with_sound(dir, 200.0, |i| tone(i, 8_000.0));
    let clip = d.place(&item, "A1", 0.0);
    // long, so that a new wave is not made within a frame or two; shorter than its media, so it can be made longer
    d.lengthen(clip, "out", -2_000);
    d.view(0.0, 160.0);
    d.wait_until("the source's waveform", |d| d.height(clip, 0.2, 0.8) > 0.2);
    let dry = d.shown_height(clip);
    d.apply(clip, "lowpass", &[("cutoff", 600.0)]);
    d.settle();
    let wet = d.shown_height(clip);
    assert!(wet < 0.2 * dry, "the premise: {wet} of {dry}");
    let at = d.item(clip).effects.iter().position(|e| e.effect == "lowpass").unwrap();
    (d, clip, dry, wet, at)
}

/// The effects of a clip switched off and on again keep its wave, also when the clip was cut or trimmed in between.
#[test]
fn effects_off_and_on_around_a_cut_or_a_trim_keep_the_wave() {
    for delta in [None, Some(-50), Some(50)] {
        let dir = tempfile::tempdir().unwrap();
        let (mut d, clip, dry, wet, at) = low_passed(&dir);
        d.exec("effects.toggleEnabled", json!({"clip": clip, "index": at}));
        d.frames(1);
        match delta {
            None => d.exec("timeline.razor", json!({"clip": clip, "time": ticks(60.0)})),
            Some(frames) => d.exec("timeline.trim", json!({"clip": clip, "edge": "out", "mode": "regular", "deltaFrames": frames})),
        };
        d.frames(1);
        let parts = d.clips();
        assert_eq!(parts.len(), if delta.is_none() { 2 } else { 1 }, "the premise");
        for part in &parts {
            let at = d.item(*part).effects.iter().position(|e| e.effect == "lowpass").unwrap();
            d.exec("effects.toggleEnabled", json!({"clip": part, "index": at}));
        }
        for part in parts {
            let next = d.shown_height(part);
            assert!((next - wet).abs() < 0.05 * dry, "trim {delta:?}, part {part}: {next}, not {wet} (dry {dry})");
        }
        assert!(!d.harness.state().tl.peaks.effects_settled(), "the premise: the new wave is not made yet");
    }
}

/// The same while the wave of a new value is not made yet: the older wave stays on show.
#[test]
fn effects_off_and_on_before_the_new_wave_is_made_keep_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, clip, dry, wet, at) = low_passed(&dir);
    d.set(clip, "lowpass", "cutoff", 1_000.0);
    d.frames(1);
    d.exec("effects.toggleEnabled", json!({"clip": clip, "index": at}));
    d.frames(1);
    d.exec("effects.toggleEnabled", json!({"clip": clip, "index": at}));
    let next = d.shown_height(clip);
    assert!((next - wet).abs() < 1e-3, "on the next frame: {next}, not {wet} (dry {dry})");
}

/// Two effects switched off one after the other, a cut or a trim, and both on again: the wave made with both is back.
#[test]
fn two_effects_off_and_on_around_a_cut_or_a_trim_keep_the_wave() {
    for delta in [None, Some(-50), Some(50)] {
        let dir = tempfile::tempdir().unwrap();
        let (mut d, clip, dry, _, _) = low_passed(&dir);
        d.apply(clip, "highpass", &[("cutoff", 100.0)]);
        d.settle();
        let wet = d.shown_height(clip);
        assert!(wet < 0.2 * dry, "the premise: {wet} of {dry}");
        let toggle = |d: &mut Driver, clip: u64, effect: &str| {
            let at = d.item(clip).effects.iter().position(|e| e.effect == effect).unwrap();
            d.exec("effects.toggleEnabled", json!({"clip": clip, "index": at}));
        };
        for effect in ["lowpass", "highpass"] {
            toggle(&mut d, clip, effect);
            d.frames(1);
        }
        match delta {
            None => d.exec("timeline.razor", json!({"clip": clip, "time": ticks(60.0)})),
            Some(frames) => d.exec("timeline.trim", json!({"clip": clip, "edge": "out", "mode": "regular", "deltaFrames": frames})),
        };
        d.frames(1);
        let parts = d.clips();
        assert_eq!(parts.len(), if delta.is_none() { 2 } else { 1 }, "the premise");
        for effect in ["lowpass", "highpass"] {
            for part in &parts {
                toggle(&mut d, *part, effect);
            }
            d.frames(1);
        }
        for part in parts {
            let next = d.shown_height(part);
            assert!((next - wet).abs() < 0.05 * dry, "trim {delta:?}, part {part}: {next}, not {wet} (dry {dry})");
        }
        assert!(!d.harness.state().tl.peaks.effects_settled(), "the premise: the new wave is not made yet");
    }
}
