use super::*;
use crate::{AudioOut, shuttle_mix_rate};
use filmcraft_engine::Session;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

struct Device {
    ready: bool,
    starts: Arc<AtomicUsize>,
    reading: Option<u64>,
}

impl AudioOut for Device {
    fn sample_rate(&self) -> u32 {
        48000
    }
    fn channels(&self) -> usize {
        2
    }
    fn configure(&mut self, hardware: &filmcraft_engine::settings::AudioHardwarePrefs, _: Option<u32>) {
        self.ready = hardware.default_output == "available";
    }
    fn start(&mut self, _: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
        self.starts.fetch_add(1, Ordering::Relaxed);
        if self.ready { Ok(48000) } else { Err("device unavailable".into()) }
    }
    fn stop(&mut self) {}
    fn played_frames(&self) -> Option<u64> {
        self.reading
    }
}

/// Checks that `shuttle_mix_rate` returns the expected mix rate for forward and reverse speeds,
/// and that forward shuttle playback opens the audio device and keeps it as the master clock.
#[test]
fn shuttle_speeds_keep_audio_enabled() {
    assert_eq!(shuttle_mix_rate(48_000, 1.0), Some(48_000));
    assert_eq!(shuttle_mix_rate(48_000, 2.0), Some(24_000));
    assert_eq!(shuttle_mix_rate(48_000, 4.0), Some(12_000));
    // Reverse speeds now return Some(device_rate); the mixer closure handles reversal.
    assert_eq!(shuttle_mix_rate(48_000, -0.5), Some(48_000));
    assert_eq!(shuttle_mix_rate(48_000, -1.0), Some(48_000));
    assert_eq!(shuttle_mix_rate(48_000, -2.0), Some(48_000));
    assert_eq!(shuttle_mix_rate(48_000, -4.0), Some(48_000));
    assert_eq!(shuttle_mix_rate(0, 2.0), None);
    assert_eq!(shuttle_mix_rate(48_000, f64::NAN), None);

    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let starts = Arc::new(AtomicUsize::new(0));
    app.audio = Some(Box::new(Device { ready: true, starts: starts.clone(), reading: Some(0) }));
    app.play(2.0);
    app.end_preroll(0.0);
    assert_eq!(starts.load(Ordering::Relaxed), 1, "2x playback must start audio output");
    assert!(app.playback.audio_clock, "the device is still the master clock");
    app.stop();
}

/// Verifies that `play(-1.0)` opens the audio device and uses it as the master clock,
/// matching the contract introduced by the reverse-audio-playback feature.
#[test]
fn reverse_shuttle_playback_starts_audio() {
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let starts = Arc::new(AtomicUsize::new(0));
    app.audio = Some(Box::new(Device { ready: true, starts: starts.clone(), reading: Some(0) }));
    app.play(-1.0);
    app.end_preroll(0.0);
    assert_eq!(starts.load(Ordering::Relaxed), 1, "reverse playback must start audio output");
    assert!(app.playback.audio_clock, "the device is still the master clock");
    app.stop();
}

/// Verifies that stopping reverse playback and resuming forward playback opens a fresh audio stream,
/// keeping the device as the master clock for the new direction.
#[test]
fn stopping_reverse_and_resuming_forward_restarts_audio() {
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let starts = Arc::new(AtomicUsize::new(0));
    app.audio = Some(Box::new(Device { ready: true, starts: starts.clone(), reading: Some(0) }));
    app.play(-1.0);
    app.end_preroll(0.0);
    assert_eq!(starts.load(Ordering::Relaxed), 1, "reverse must start audio");
    assert!(app.playback.audio_clock);
    app.stop();
    assert!(!app.playback.playing, "must be stopped");
    app.play(1.0);
    app.end_preroll(0.0);
    assert_eq!(starts.load(Ordering::Relaxed), 2, "forward after reverse must open a fresh audio stream");
    assert!(app.playback.audio_clock, "device must be master clock for forward play");
    app.stop();
}

/// A headset that runs at another rate than at its last open: it says so only when it opens.
struct Retuned {
    /// The rate it reports while stopped, then the one it last opened at.
    rate: u32,
    /// The rate of each open in turn; the last one stays.
    opens_at: Vec<u32>,
    /// How many opens there were, and what the last one was given to play.
    heard: Arc<std::sync::Mutex<(usize, Vec<f32>)>>,
}

impl AudioOut for Retuned {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn start(&mut self, mut fill: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
        let mut heard = self.heard.lock().unwrap();
        self.rate = self.opens_at.get(heard.0).or(self.opens_at.last()).copied().unwrap();
        heard.0 += 1;
        heard.1 = vec![0.0; 2048];
        fill(&mut heard.1, 2);
        Ok(self.rate)
    }
    fn stop(&mut self) {}
    fn played_frames(&self) -> Option<u64> {
        Some(0)
    }
}

/// The first sound after the output changed its rate is mixed for the rate the output opened at: a 440 Hz tone stays
/// at 440 Hz in the Program monitor, the Source monitor and the Text to Speech preview. An output that changes again
/// is not played at the wrong speed.
#[test]
fn an_output_that_opens_at_another_rate_gets_a_mix_for_that_rate() {
    let tone: Vec<f32> = (0..48_000 * 4).map(|i| (0.2 * (std::f64::consts::TAU * 440.0 * i as f64 / 48_000.0).sin()) as f32).collect();
    let level = |buf: &[f32], hz: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, frame) in buf.as_chunks::<2>().0.iter().enumerate() {
            let phase = std::f64::consts::TAU * hz * i as f64 / 24_000.0;
            re += f64::from(frame[0]) * phase.cos();
            im += f64::from(frame[0]) * phase.sin();
        }
        2.0 * re.hypot(im) / (buf.len() / 2) as f64
    };
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    let inter: Vec<f32> = tone.iter().flat_map(|x| [*x, *x]).collect();
    let bytes: Arc<[u8]> = filmcraft_engine::previews::write_wav_f32(&inter, 48_000).into();
    let item = filmcraft_engine::commands::import_bytes(&mut session, "/rate-tone.wav", bytes, None).unwrap();
    session.execute("timeline.place", json!({"item":item.0,"audioTrack":"A1","seconds":0.0})).unwrap();
    session.execute("source.open", json!({"item":item.0})).unwrap();
    session.tts_preview = Some(Arc::new(filmcraft_tts::Audio { samples: tone, sample_rate: 48_000 }));
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    for monitor in ["program", "source", "speech"] {
        for (opens_at, settles) in [(vec![24_000], true), (vec![24_000, 48_000], false)] {
            let heard = Arc::new(std::sync::Mutex::new((0, Vec::new())));
            app.audio = Some(Box::new(Retuned { rate: 48_000, opens_at, heard: heard.clone() }));
            let sounding = match monitor {
                "program" => {
                    app.session.set_playhead(Tick::ZERO);
                    app.play(1.0);
                    app.end_preroll(0.0);
                    app.playback.audio_clock
                }
                "source" => {
                    app.play_source().unwrap();
                    app.source_playback.clock.audio_clock
                }
                _ => app.play_tts_preview().is_ok(),
            };
            let (opens, buf) = heard.lock().unwrap().clone();
            assert_eq!(opens, 2, "{monitor}: one more open, not more");
            assert_eq!(sounding, settles, "{monitor}: plays only at the rate it mixed for");
            if settles {
                assert!(level(&buf, 440.0) > 0.08 && level(&buf, 880.0) < 0.03, "{monitor}: mixed at 24 kHz");
            } else if monitor != "speech" {
                let retry = if monitor == "program" { app.playback.audio_retry_at } else { app.source_playback.clock.audio_retry_at };
                assert!(retry > 0.0, "{monitor}: the wall clock runs on and the output is tried again");
            }
            app.stop();
            app.stop_source();
        }
    }
}

/// Capture the block primed by the real shuttle playback path, without relying on a
/// physical device or consuming the producer faster than a device would.
#[test]
fn maintain_pitch_shuttling_controls_the_samples_sent_to_the_device() {
    use std::sync::Mutex;
    struct Capture(Arc<Mutex<Vec<f32>>>);
    impl AudioOut for Capture {
        fn start(&mut self, mut fill: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
            let mut buf = vec![0.0; 2048];
            fill(&mut buf, 2);
            *self.0.lock().unwrap() = buf;
            Ok(48_000)
        }
        fn stop(&mut self) {}
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn played_frames(&self) -> Option<u64> {
            Some(4_800)
        }
    }
    fn assert_shuttle_tones(buf: &[f32], maintain: bool, speed: f64) {
        let amplitude = |samples: &[f32], ch: usize, hz: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, frame) in samples.as_chunks::<2>().0.iter().enumerate() {
                let phase = std::f64::consts::TAU * hz * i as f64 / 48_000.0;
                re += f64::from(frame[ch]) * phase.cos();
                im += f64::from(frame[ch]) * phase.sin();
            }
            2.0 * re.hypot(im) / (samples.len() / 2) as f64
        };
        for (ch, tone) in [440.0, 660.0].into_iter().enumerate() {
            let hz = if maintain { tone } else { tone * speed };
            let level = amplitude(buf, ch, hz);
            assert!(level > 0.08, "maintain={maintain}, speed={speed}, channel={ch}: {hz} Hz level={level}");
            if speed != 1.0 {
                let wrong = if maintain { tone * speed } else { tone };
                assert!(amplitude(buf, ch, wrong) < level * 0.3, "wrong pitch {wrong} Hz at {speed}x, maintain={maintain}");
            }
        }
    }
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    let inter: Vec<f32> =
        (0..48_000 * 8).flat_map(|i| [440.0, 660.0].map(|hz| (0.2 * (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin()) as f32)).collect();
    let bytes: Arc<[u8]> = filmcraft_engine::previews::write_wav_f32(&inter, 48_000).into();
    let item = filmcraft_engine::commands::import_bytes(&mut session, "/shuttle-tone.wav", bytes, None).unwrap();
    session.execute("timeline.place", json!({"item":item.0,"audioTrack":"A1","seconds":0.0})).unwrap();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let samples = Arc::new(Mutex::new(Vec::new()));
    app.audio = Some(Box::new(Capture(samples.clone())));
    let mut normal = None;
    for maintain in [true, false] {
        app.session.prefs.audio.maintain_pitch_shuttling = maintain;
        for speed in [0.5, 1.0, 1.5, 2.0, 4.0] {
            app.session.set_playhead(Tick::from_seconds_f64(1.0));
            let expected = app.session.sequence_rate().snap(app.session.playhead() + Tick::from_seconds_f64(0.1 * speed));
            app.play(speed);
            app.end_preroll(0.0);
            assert!(app.playback.audio_clock);
            let buf = samples.lock().unwrap();
            assert_shuttle_tones(&buf, maintain, speed);
            if speed == 1.0 {
                if let Some(previous) = &normal {
                    assert_eq!(&*buf, previous, "1x must bypass pitch processing");
                } else {
                    normal = Some(buf.clone());
                }
            }
            drop(buf);
            app.advance_playback(&egui::Context::default());
            assert_eq!(app.session.playhead(), expected, "the device clock must advance the timeline at {speed}x, snapped to a video frame");
            app.stop();
        }
    }
}

/// Verifies that toggling the maintain-pitch preference while playing restarts the audio device
/// at the current playhead position, and that out-of-range speeds keep audio silent.
#[test]
fn changing_pitch_preference_restarts_audio_at_the_current_playhead() {
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let starts = Arc::new(AtomicUsize::new(0));
    app.audio = Some(Box::new(Device { ready: true, starts: starts.clone(), reading: Some(0) }));
    app.session.prefs.audio_hardware.default_output = "available".into();
    app.apply_prefs(&ctx);
    app.play(2.0);
    app.end_preroll(0.0);
    assert_eq!(starts.load(Ordering::Relaxed), 1);
    app.session.set_playhead(Tick::from_seconds_f64(2.0));
    let position = app.session.playhead();
    for (maintain, expected_starts) in [(false, 2), (true, 3)] {
        app.session.execute("prefs.set", json!({"key":"audio.maintainPitchShuttling","value":maintain})).unwrap();
        app.apply_prefs(&ctx);
        assert_eq!(starts.load(Ordering::Relaxed), expected_starts);
        assert!(app.playback.audio_clock);
        assert_eq!(app.playback.speed, 2.0);
        assert_eq!(app.playback.anchor_tick, app.session.playhead());
        assert_eq!(app.session.playhead(), position);
        app.apply_prefs(&ctx);
        assert_eq!(starts.load(Ordering::Relaxed), expected_starts, "unchanged settings do not restart");
    }
    for speed in [-8.0, 8.0] {
        app.play(speed);
        app.end_preroll(0.0);
        assert!(!app.playback.audio_clock, "unsupported speed {speed} remains silent");
    }
    assert_eq!(starts.load(Ordering::Relaxed), 3);
    app.stop();
}

#[test]
fn changing_hardware_recovers_wall_clock_playback_without_rewinding() {
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let starts = Arc::new(AtomicUsize::new(0));
    app.audio = Some(Box::new(Device { ready: false, starts: starts.clone(), reading: Some(0) }));
    app.apply_prefs(&ctx);
    app.play(1.0);
    app.end_preroll(0.0);
    assert!(!app.playback.audio_clock);
    app.session.set_playhead(Tick::from_seconds_f64(2.0));
    app.session.prefs.audio_hardware.default_output = "available".into();
    app.apply_prefs(&ctx);
    assert_eq!(starts.load(Ordering::Relaxed), 2);
    assert!(app.playback.audio_clock);
    assert_eq!(app.playback.anchor_tick, app.session.playhead());
    app.stop();
}

/// #1622: `playhead.set` while playback runs moves the playing playhead, and the clock
/// continues from the new position — it used to report success and be overwritten by the
/// next playback tick.
#[test]
fn playhead_set_during_playback_continues_from_the_new_position() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &ctx);
    let starts = Arc::new(AtomicUsize::new(0));
    // a device that never consumes: the audio clock holds the playhead at its anchor
    app.audio = Some(Box::new(Device { ready: true, starts: starts.clone(), reading: Some(0) }));
    app.play(1.0);
    app.end_preroll(0.0);
    assert!(app.playback.audio_clock);
    let run = |time: f64, app: &mut FilmcraftApp| {
        let mut out = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
        out.textures_delta.clear();
    };
    run(0.5, &mut app);
    // The command runs between egui passes, so `invoke` sees the previous pass's 0.5 s time.
    // It moves the playhead through the same command path the control channel uses.
    let starts_before_set = starts.load(Ordering::Relaxed);
    let r = crate::menus::invoke(&mut app, &ctx, "playhead.set", json!({"seconds": 5.0})).unwrap();
    assert!(starts.load(Ordering::Relaxed) > starts_before_set, "playhead.set restarts the active audio stream");
    let want = Tick(r["time"].as_i64().expect("the set time"));
    assert!(want > Tick::from_seconds_f64(4.9), "the playhead moved to the requested second: {want:?}");
    assert_eq!(app.session.playhead(), want);
    assert!(app.playback.playing, "playback keeps running through the move");
    assert_eq!(app.playback.anchor_tick, want, "the playback clock re-based on the move");
    // the next playback tick continues from the moved playhead
    run(1.0, &mut app);
    assert_eq!(app.session.playhead(), want, "playback did not snap back to the old anchor");
    app.stop();
}

/// A short backward seek while playing (below the smoothing's 250 ms jump threshold) must move
/// the playhead the Timeline shows, not only the session position (#1622).
#[test]
fn playhead_set_backward_during_playback_moves_the_shown_playhead() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &ctx);
    let starts = Arc::new(AtomicUsize::new(0));
    // a device that never consumes: the audio clock holds the playhead at its anchor
    app.audio = Some(Box::new(Device { ready: true, starts: starts.clone(), reading: Some(0) }));
    app.session.set_playhead(Tick::from_seconds_f64(5.0));
    let five = app.session.playhead();
    app.play(1.0);
    app.end_preroll(0.0);
    assert!(app.playback.audio_clock);
    let run = |time: f64, app: &mut FilmcraftApp| {
        let mut out = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
        out.textures_delta.clear();
    };
    app.set_now_for_test(0.5);
    run(0.5, &mut app);
    let before = app.shown_playhead();
    assert_eq!(before, five, "the playhead is drawn at 5 s while playing");
    // The command runs between egui passes, so `invoke` sees the previous pass's time.
    app.set_now_for_test(0.6);
    let r = crate::menus::invoke(&mut app, &ctx, "playhead.set", json!({"seconds": 4.8})).unwrap();
    let want = Tick(r["time"].as_i64().expect("the set time"));
    assert!(want < before, "the move goes backward: {before:?} -> {want:?}");
    assert!(before.seconds() - want.seconds() < 0.25, "the step is below the smoothing jump threshold: {before:?} -> {want:?}");
    assert_eq!(app.session.playhead(), want);
    assert_eq!(app.shown_playhead(), want, "the Timeline shows the moved playhead at once");
    assert!(app.playback.playing, "playback keeps running through the move");
    // the next playback tick continues from the moved position instead of snapping back
    app.set_now_for_test(0.7);
    run(0.7, &mut app);
    assert_eq!(app.session.playhead(), want, "playback stays at the re-anchored position");
    assert_eq!(app.shown_playhead(), want, "the shown playhead does not snap back");
    app.stop();
}

/// A control request can arrive on a hidden logic tick, where egui's input time is still the
/// previous UI pass: the re-anchor must take the playback clock, or the next tick jumps by the
/// staleness and can run the playhead into the sequence end.
#[test]
fn playhead_set_on_a_hidden_tick_reanchors_on_the_playback_clock() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &ctx);
    app.play(1.0);
    app.end_preroll(0.0);
    assert!(!app.playback.audio_clock, "no audio output: the wall clock drives playback");
    // the hidden tick runs at 10 s; the last UI pass saw 0.5 s
    app.set_now_for_test(10.0);
    let mut output = ctx.run_ui(egui::RawInput { time: Some(0.5), ..Default::default() }, |_| {});
    output.textures_delta.clear();
    let r = crate::menus::invoke(&mut app, &ctx, "playhead.set", json!({"seconds": 2.0})).unwrap();
    let want = Tick(r["time"].as_i64().expect("the set time"));
    assert_eq!(app.playback.anchor_tick, want);
    assert_eq!(app.playback.anchor_time, 10.0, "the re-anchor took the playback clock, not egui's stale time");
    // the next tick continues from the move instead of jumping by the stale 9.5 s
    app.set_now_for_test(10.5);
    let mut output = ctx.run_ui(egui::RawInput { time: Some(0.5), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
    output.textures_delta.clear();
    // one 0.5 s tick from the requested position, snapped to the sequence frame rate
    assert_eq!(app.session.playhead(), app.session.sequence_rate().snap(want + Tick::from_seconds_f64(0.5)));
    app.stop();
}

#[test]
fn reanchoring_audio_clock_resets_stall_watchdog() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &ctx);
    app.audio = Some(Box::new(Device { ready: true, starts: Arc::new(AtomicUsize::new(0)), reading: Some(0) }));
    app.play(1.0);
    app.end_preroll(0.0);
    assert!(app.playback.audio_clock);
    // A freshly restarted stream reports zero frames until the device consumes its first block.
    app.playback.audio_seen = (0, 0.0);
    app.session.set_playhead(Tick::from_seconds_f64(5.0));
    app.reanchor_playback(10.0);

    // The watchdog compares against `app.now()`, not the raw input time: without this the stall
    // interval would be read from the host clock near zero and the test could pass without the
    // `audio_seen` reset in `reanchor_playback`.
    app.set_now_for_test(10.5);
    let mut output = ctx.run_ui(egui::RawInput { time: Some(10.5), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
    output.textures_delta.clear();
    assert!(app.playback.audio_clock, "a fresh stream must not trip the stall watchdog");
    assert_eq!(app.session.playhead(), app.playback.anchor_tick, "the audio clock stays at the re-anchored position");
    app.stop();
}

/// A device that loses its playback clock resumes from the displayed frame and reports a status message.
#[test]
fn a_failed_device_clock_resumes_from_the_displayed_frame() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    app.audio = Some(Box::new(Device { ready: true, starts: Arc::new(AtomicUsize::new(0)), reading: None }));
    let displayed = app.session.sequence_rate().tick_of(48);
    app.session.set_playhead(displayed);
    app.playback.playing = true;
    app.playback.audio_clock = true;
    app.playback.anchor_tick = Tick::ZERO;
    app.playback.anchor_time = 0.0;
    app.set_now_for_test(10.0);
    let mut output = ctx.run_ui(egui::RawInput { time: Some(10.0), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
    output.textures_delta.clear();
    assert!(!app.playback.audio_clock);
    assert_eq!(app.playback.anchor_tick, displayed);
    assert_eq!(app.session.playhead(), displayed);
    assert!(app.ui.status.contains("Audio output failed"));
    app.stop();
}

/// A stream the device dropped, which `recover` restarts on the same clock.
struct Restartable {
    reading: Option<u64>,
}

impl AudioOut for Restartable {
    fn start(&mut self, _: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
        Ok(48000)
    }
    fn stop(&mut self) {}
    fn sample_rate(&self) -> u32 {
        48000
    }
    fn played_frames(&self) -> Option<u64> {
        self.reading
    }
    fn recover(&mut self) {
        self.reading = self.reading.or(Some(48_000));
    }
}

/// A recovered stream keeps the device clock and the sound keeps playing.
#[test]
fn a_restarted_stream_keeps_the_device_clock_and_the_sound() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    app.audio = Some(Box::new(Restartable { reading: None }));
    app.playback.playing = true;
    app.playback.audio_clock = true;
    app.playback.anchor_tick = Tick::ZERO;
    app.playback.anchor_time = 0.0;
    app.playback.audio_seen = (0, 10.0);
    app.set_now_for_test(10.0);
    let mut output = ctx.run_ui(egui::RawInput { time: Some(10.0), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
    output.textures_delta.clear();
    assert!(app.playback.audio_clock, "the restarted stream is still the master clock");
    assert!(!app.ui.status.contains("Audio output failed"));
    // 48 000 frames played at 48 kHz: one second in, on a frame boundary
    let (shown, second) = (app.session.playhead(), Tick::from_seconds_f64(1.0));
    assert!(shown <= second && shown + app.session.sequence_rate().frame_duration() > second, "the playhead follows the frames the device played: {shown:?}");
    app.stop();
}

/// A device whose stream dies mid-play (`ticking`) or whose open fails (`opens`).
struct Reviving {
    starts: Arc<AtomicUsize>,
    opens: Arc<AtomicBool>,
    ticking: Arc<AtomicBool>,
}

impl AudioOut for Reviving {
    fn start(&mut self, _: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
        self.starts.fetch_add(1, Ordering::Relaxed);
        if self.opens.load(Ordering::Relaxed) { Ok(48_000) } else { Err("device unavailable".into()) }
    }
    fn stop(&mut self) {}
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn played_frames(&self) -> Option<u64> {
        self.ticking.load(Ordering::Relaxed).then_some(0)
    }
}

/// A lost output is reopened on retry and the sound returns without pause/play.
#[test]
fn a_lost_output_is_reopened_and_the_sound_returns() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let ticking = Arc::new(AtomicBool::new(true));
    app.audio = Some(Box::new(Reviving { starts: starts.clone(), opens: Arc::new(AtomicBool::new(true)), ticking: ticking.clone() }));
    app.play(1.0);
    app.end_preroll(0.0);
    assert!(app.playback.audio_clock && starts.load(Ordering::Relaxed) == 1);
    // the stream dies: the device stops reporting a playback clock
    ticking.store(false, Ordering::Relaxed);
    app.set_now_for_test(10.0);
    let mut output = ctx.run_ui(egui::RawInput { time: Some(10.0), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
    output.textures_delta.clear();
    assert!(!app.playback.audio_clock);
    // the device recovers before the next retry: playback reopens it itself
    ticking.store(true, Ordering::Relaxed);
    app.set_now_for_test(10.0 + AUDIO_RETRY_S + 0.5);
    let mut output = ctx.run_ui(egui::RawInput { time: Some(10.0 + AUDIO_RETRY_S + 0.5), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
    output.textures_delta.clear();
    assert_eq!(starts.load(Ordering::Relaxed), 2, "the output is reopened without pause/play");
    assert!(app.playback.audio_clock, "the fresh stream is the master clock again");
    app.stop();
}

/// A device that becomes available mid-playback starts sounding on the next retry.
#[test]
fn a_device_that_appears_mid_playback_starts_sounding() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let opens = Arc::new(AtomicBool::new(false));
    app.audio = Some(Box::new(Reviving { starts: starts.clone(), opens: opens.clone(), ticking: Arc::new(AtomicBool::new(true)) }));
    app.play(1.0);
    app.end_preroll(0.0);
    assert!(!app.playback.audio_clock, "no device yet: playing on the wall clock");
    // headphones plug in while playing: the next retry opens them
    opens.store(true, Ordering::Relaxed);
    app.set_now_for_test(AUDIO_RETRY_S + 0.5);
    let mut output = ctx.run_ui(egui::RawInput { time: Some(AUDIO_RETRY_S + 0.5), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
    output.textures_delta.clear();
    assert_eq!(starts.load(Ordering::Relaxed), 2, "the output is retried without pause/play");
    assert!(app.playback.audio_clock);
    app.stop();
}

/// #2633: a press that only moves the playhead has nothing to stop, so it must not close the
/// audio stream (closing it makes the next scrub grain open the device again).
#[test]
fn only_a_running_transport_has_something_to_stop() {
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width": 16, "height": 16})).unwrap();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    assert!(!app.transport_running(), "nothing runs in a new project");
    app.playback.playing = true;
    assert!(app.transport_running(), "Program playback runs a transport");
    app.playback.playing = false;
    app.source_playback.clock.playing = true;
    assert!(app.transport_running(), "Source playback runs one");
    app.source_playback.clock.playing = false;
    app.playback.preroll = Some(0.0);
    assert!(app.transport_running(), "a preroll runs one");
    app.playback.preroll = None;
    assert!(!app.transport_running());
    app.playback.audio_clock = true;
    assert!(app.transport_running(), "an output a panicked frame left playing is stopped too");
    app.playback.audio_clock = false;
    assert!(!app.transport_running());
    // A recording pass runs a transport too, and `stop()` ends it.
    let seq = app.session.state.active_sequence.unwrap();
    app.session.mixrec.seq = Some(seq);
    assert!(app.transport_running(), "an automation pass runs one");
    app.session.mixrec.seq = None;
    app.session.mcrec.seq = Some(seq);
    assert!(app.transport_running(), "a multicam pass runs one");
    app.session.mcrec.seq = None;
    app.session.voiceover.rec = Some(filmcraft_engine::voiceover::Recording {
        seq,
        track: filmcraft_project::TrackId(0),
        record_start: filmcraft_time::Tick::ZERO,
        capture_start: filmcraft_time::Tick::ZERO,
        punch_out: None,
        format: filmcraft_engine::voiceover::InputFormat { sample_rate: 48_000, channels: 1 },
        channel: 0,
        epoch: app.session.document_epoch,
    });
    assert!(app.transport_running(), "a voice-over take runs one");
    app.session.voiceover.rec = None;
    assert!(!app.transport_running());
}

/// A Text to Speech preview plays without `playing`; a seek stops it, while a seek with nothing
/// sounding leaves the output (and the scrub stream on it) alone.
#[test]
fn a_scrub_stops_a_text_to_speech_preview_but_not_an_idle_output() {
    struct Counting(Arc<AtomicUsize>);
    impl AudioOut for Counting {
        fn sample_rate(&self) -> u32 {
            48000
        }
        fn channels(&self) -> usize {
            2
        }
        fn configure(&mut self, _: &filmcraft_engine::settings::AudioHardwarePrefs, _: Option<u32>) {}
        fn start(&mut self, _: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
            Ok(48000)
        }
        fn stop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn played_frames(&self) -> Option<u64> {
            None
        }
    }
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    session.tts_preview = Some(Arc::new(filmcraft_tts::Audio { samples: vec![0.0; 4800], sample_rate: 48_000 }));
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let stops = Arc::new(AtomicUsize::new(0));
    app.audio = Some(Box::new(Counting(stops.clone())));
    app.stop_for_scrub();
    assert_eq!(stops.load(Ordering::Relaxed), 0, "nothing sounds: the scrub stream is left open");
    app.play_tts_preview().unwrap();
    let before = stops.load(Ordering::Relaxed);
    app.stop_for_scrub();
    assert_eq!(stops.load(Ordering::Relaxed), before + 1, "the preview ends when the playhead moves");
    app.stop_for_scrub();
    assert_eq!(stops.load(Ordering::Relaxed), before + 1, "and a second seek has nothing left to stop");
}

/// What a recording scrub output was asked to do, next to the playback output's starts.
#[derive(Clone, Default)]
struct ScrubLog {
    rates: Arc<std::sync::Mutex<Vec<Option<u32>>>>,
    events: Arc<std::sync::Mutex<Vec<&'static str>>>,
}

struct RecordingScrubOut(ScrubLog);

impl crate::scrub::ScrubOut for RecordingScrubOut {
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn play(&mut self, _: u32, _: Box<dyn FnMut(&mut [f32], usize) + Send>) {
        self.0.events.lock().unwrap().push("scrub play");
    }
    fn stop(&mut self) {
        self.0.events.lock().unwrap().push("scrub stop");
    }
    fn release(&mut self) {
        self.0.events.lock().unwrap().push("scrub release");
    }
    fn configure(&mut self, _: &filmcraft_engine::settings::AudioHardwarePrefs, document_rate: Option<u32>) {
        self.0.rates.lock().unwrap().push(document_rate);
    }
}

/// A playback output that logs its starts into the scrub output's log.
struct LoggedDevice(Arc<std::sync::Mutex<Vec<&'static str>>>);

impl AudioOut for LoggedDevice {
    fn sample_rate(&self) -> u32 {
        48000
    }
    fn channels(&self) -> usize {
        2
    }
    fn start(&mut self, _: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
        self.0.lock().unwrap().push("playback start");
        Ok(48000)
    }
    fn stop(&mut self) {}
    fn played_frames(&self) -> Option<u64> {
        Some(0)
    }
}

/// #2633: the scrub output follows the sequence's sample rate, not only the audio settings.
/// Settings ▸ Sequence (and opening another project or sequence) changes it without touching
/// them, and `apply_prefs` returns early then, so the output kept the rate it was built with.
#[test]
fn the_scrub_output_follows_the_sequence_sample_rate() {
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width": 16, "height": 16})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let log = ScrubLog::default();
    app.scrub_out = Some(Box::new(RecordingScrubOut(log.clone())));
    app.apply_prefs(&ctx);
    let first = app.session.active_sequence().unwrap().settings.sample_rate;
    assert_eq!(*log.rates.lock().unwrap(), vec![Some(first)], "the first frame configures it");
    app.apply_prefs(&ctx);
    assert_eq!(log.rates.lock().unwrap().len(), 1, "the same rate is not configured again");
    app.session.execute("sequence.settings", json!({"sampleRate": 44100})).unwrap();
    app.apply_prefs(&ctx);
    assert_eq!(*log.rates.lock().unwrap(), vec![Some(first), Some(44_100)], "the sequence's new rate reaches it");
}

/// #2633: the scrub stream lingers for a few seconds after the last grain, so playback gives its
/// device back before opening its own stream: a device that takes one stream at a time (a raw ALSA
/// `hw:` device, an exclusive-mode output) would refuse playback's otherwise.
#[test]
fn playback_gives_the_scrub_device_back_before_it_opens_its_stream() {
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width": 16, "height": 16})).unwrap();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    app.session.prefs.audio.scrub_audio = true;
    let log = ScrubLog::default();
    app.scrub_out = Some(Box::new(RecordingScrubOut(log.clone())));
    app.audio = Some(Box::new(LoggedDevice(log.events.clone())));
    // A scrub: the playhead moves under a held button, and a grain plays on the scrub output.
    app.scrub_tick(0.0, true, false);
    app.session.set_playhead(filmcraft_time::Tick::from_seconds_f64(2.0));
    assert!(app.scrub_tick(0.02, true, false), "the scrub stream is open");
    app.play(1.0);
    app.end_preroll(0.0);
    let events = log.events.lock().unwrap().clone();
    let pos = |e: &str| events.iter().position(|x| *x == e);
    let (Some(release), Some(start)) = (pos("scrub release"), pos("playback start")) else {
        panic!("expected a release and a playback start: {events:?}");
    };
    assert!(pos("scrub play").is_some_and(|p| p < release), "{events:?}");
    assert!(release < start, "the scrub device is given back before playback opens: {events:?}");
    assert!(!app.scrub.is_open(), "the scrub stream counts as closed");
    app.stop();
}

/// Bluetooth headphones: the clock stands at 0 while they wake.
struct Waking(Arc<AtomicBool>);

impl AudioOut for Waking {
    fn start(&mut self, _: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
        Ok(48_000)
    }
    fn stop(&mut self) {}
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn played_frames(&self) -> Option<u64> {
        Some(0)
    }
    fn waking(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Playback waits for waking headphones, however long they take; once awake, a clock that stands
/// still is a stall as before.
#[test]
fn playback_waits_for_headphones_to_wake() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    let waking = Arc::new(AtomicBool::new(true));
    app.audio = Some(Box::new(Waking(waking.clone())));
    app.set_now_for_test(10.0);
    app.play(1.0);
    app.end_preroll(10.0);
    let start = app.session.playhead();
    let step = |app: &mut FilmcraftApp, now: f64| {
        app.set_now_for_test(now);
        let mut output = ctx.run_ui(egui::RawInput { time: Some(now), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
        output.textures_delta.clear();
    };
    for now in [10.1, 10.2, 11.0, 11.5] {
        step(&mut app, now);
        assert!(app.playback.audio_clock, "waking is not a stall ({now})");
        assert_eq!((app.session.playhead(), app.shown_playhead()), (start, start), "the picture waits with the sound ({now})");
    }
    waking.store(false, Ordering::Relaxed);
    step(&mut app, 11.6);
    assert!(app.playback.audio_clock);
    step(&mut app, 11.5 + AUDIO_STALL_S + 0.1);
    assert!(!app.playback.audio_clock, "a device that never plays still gives up its clock");
    app.stop();
}

/// The Source monitor waits for waking headphones too.
#[test]
fn source_playback_waits_for_headphones_to_wake() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let sequence = session.state.active_sequence.unwrap();
    session.execute("source.open", json!({"item": sequence.0})).unwrap();
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    app.audio = Some(Box::new(Waking(Arc::new(AtomicBool::new(true)))));
    app.set_now_for_test(10.0);
    app.shuttle_source(1.0).unwrap();
    for now in [10.0, 10.5, 11.5] {
        app.set_now_for_test(now);
        let mut output = ctx.run_ui(egui::RawInput { time: Some(now), ..Default::default() }, |ui| app.advance_source_playback(ui.ctx()));
        output.textures_delta.clear();
        assert!(app.source_playback.clock.audio_clock, "waking is not a stall ({now})");
    }
    app.stop_source();
}

/// A microphone that counts how often its capture starts over.
struct Microphone(Arc<AtomicUsize>, Arc<AtomicUsize>);

impl filmcraft_engine::voiceover::AudioInput for Microphone {
    fn devices(&self) -> Vec<String> {
        vec!["Microphone".into()]
    }
    fn channels(&self, _: &str) -> u16 {
        1
    }
    fn start(&mut self, _: &str, sample_rate: u32) -> Result<filmcraft_engine::voiceover::InputFormat, String> {
        Ok(filmcraft_engine::voiceover::InputFormat { sample_rate, channels: 1 })
    }
    fn read(&mut self, frames: usize) -> Vec<Vec<f32>> {
        vec![vec![0.0; frames]]
    }
    fn discard(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
    fn drop_oldest(&mut self, frames: usize) {
        // the capture starts over too, from a later sample
        self.0.fetch_add(1, Ordering::Relaxed);
        self.1.store(frames, Ordering::Relaxed);
    }
    fn stop(&mut self) {}
}

/// Bluetooth headphones whose output can fail, and whose clock starts over with each stream.
#[derive(Default)]
struct Headset {
    waking: AtomicBool,
    lost: AtomicBool,
    /// The device fails to open.
    broken: AtomicBool,
    played: AtomicU64,
    opens: AtomicUsize,
}

impl AudioOut for Arc<Headset> {
    fn start(&mut self, _: Box<dyn FnMut(&mut [f32], usize) + Send>) -> Result<u32, String> {
        self.opens.fetch_add(1, Ordering::Relaxed);
        if self.broken.load(Ordering::Relaxed) {
            return Err("device unavailable".into());
        }
        self.played.store(0, Ordering::Relaxed);
        self.lost.store(false, Ordering::Relaxed);
        Ok(48_000)
    }
    fn stop(&mut self) {}
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn played_frames(&self) -> Option<u64> {
        (!self.lost.load(Ordering::Relaxed)).then(|| self.played.load(Ordering::Relaxed))
    }
    fn waking(&self) -> bool {
        self.waking.load(Ordering::Relaxed)
    }
}

/// A voice-over take from time 0 that plays on a [`Headset`] since the host time 10 s.
struct Take {
    app: FilmcraftApp,
    ctx: egui::Context,
    headset: Arc<Headset>,
    discards: Arc<AtomicUsize>,
    /// Frames the last partial drop took off the front of the capture.
    dropped: Arc<AtomicUsize>,
}

impl Take {
    fn start(waking: bool) -> Self {
        let mut session = Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let (discards, dropped) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        session.voiceover.input = Some(Box::new(Microphone(discards.clone(), dropped.clone())));
        session.set_playhead(Tick::ZERO);
        session.execute("audio.voiceover.start", json!({})).unwrap();
        let mut app = FilmcraftApp::new(session, &egui::Context::default());
        let headset = Arc::new(Headset::default());
        headset.waking.store(waking, Ordering::Relaxed);
        app.audio = Some(Box::new(headset.clone()));
        app.set_now_for_test(10.0);
        app.play(1.0);
        app.end_preroll(10.0);
        Self { app, ctx: egui::Context::default(), headset, discards, dropped }
    }

    fn step(&mut self, now: f64) {
        self.app.set_now_for_test(now);
        let mut output = self.ctx.run_ui(egui::RawInput { time: Some(now), ..Default::default() }, |ui| self.app.advance_playback(ui.ctx()));
        output.textures_delta.clear();
    }

    /// The microphone runs on whatever the output does, so the playhead has to be where it is
    /// (each change of the clock may cost the part of a frame the playhead does not show).
    fn assert_in_step(&mut self, now: f64) {
        self.step(now);
        let (shown, wall) = (self.app.session.playhead().seconds(), now - 10.0);
        assert!((shown - wall).abs() < 0.2, "at {now} the playhead shows {shown}, the microphone is at {wall}");
    }

    /// The headphones are awake, and the first of the silence that woke them counts as played.
    fn wake(&self) {
        self.headset.waking.store(false, Ordering::Relaxed);
        self.headset.played.store(480, Ordering::Relaxed);
    }

    fn discards(&self) -> usize {
        self.discards.load(Ordering::Relaxed)
    }

    fn end(mut self) {
        self.app.session.execute("audio.voiceover.stop", json!({"discard": true})).unwrap();
        self.app.stop();
    }
}

/// Headphones that fail in the middle of a take and wake again on the retry: what was said is
/// kept, and the timeline runs on with the microphone, not with the headphones.
#[test]
fn headphones_that_wake_in_the_middle_of_a_take_keep_it() {
    let mut take = Take::start(false);
    let synced = take.discards();
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(11.0);
    take.headset.lost.store(true, Ordering::Relaxed);
    take.step(11.01);
    assert!(!take.app.playback.audio_clock, "premise: the output is lost");
    take.assert_in_step(11.0 + AUDIO_RETRY_S);
    take.headset.waking.store(true, Ordering::Relaxed);
    for now in [11.02, 11.4, 11.8] {
        take.assert_in_step(now + AUDIO_RETRY_S);
        assert!(take.app.playback.audio_clock, "the retry opened the headphones, and waking is no stall");
    }
    take.wake();
    take.assert_in_step(11.9 + AUDIO_RETRY_S);
    assert!(!take.app.playback.audio_behind, "the mix plays again");
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(12.9 + AUDIO_RETRY_S);
    assert!(take.app.playback.audio_clock, "the sound is back");
    assert_eq!(take.discards(), synced, "nothing that was recorded is dropped");
    take.end();
}

/// The same when the output restarts its stream by itself after a gap: the clock stood still
/// since the last sample, the microphone did not.
#[test]
fn a_restarted_stream_that_wakes_the_headphones_does_not_shift_the_take() {
    let mut take = Take::start(false);
    let synced = take.discards();
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(11.0);
    take.headset.waking.store(true, Ordering::Relaxed);
    take.assert_in_step(11.6);
    take.assert_in_step(12.3);
    take.wake();
    take.assert_in_step(12.4);
    assert!(take.app.playback.audio_clock);
    assert!(!take.app.playback.audio_behind, "the mix plays again");
    assert_eq!(take.discards(), synced, "nothing that was recorded is dropped");
    take.end();
}

/// A device that opens in the middle of a take but never plays: each stream waits for it only for
/// so long, and playback gives it up instead of opening it again and again.
#[test]
fn a_device_that_never_plays_in_the_middle_of_a_take_is_given_up() {
    const LIMIT: f64 = 3.0;
    let mut take = Take::start(false);
    let synced = take.discards();
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(11.0);
    let before = take.headset.opens.load(Ordering::Relaxed);
    let (mut opens, mut opened) = (before, 11.0);
    let mut shown = take.app.session.playhead();
    for tenth in 111..=250 {
        let now = f64::from(tenth) / 10.0;
        // the limit starts over with every stream
        take.headset.waking.store(now - opened < LIMIT, Ordering::Relaxed);
        take.assert_in_step(now);
        let playhead = take.app.session.playhead();
        assert!(playhead >= shown, "at {now} the playhead steps back from {shown:?} to {playhead:?}");
        shown = playhead;
        let count = take.headset.opens.load(Ordering::Relaxed);
        if count != opens {
            (opens, opened) = (count, now);
        }
    }
    assert_eq!(opens, before + 1, "only the silence that was to wake the device was opened");
    assert!(!take.app.playback.audio_clock, "the device is given up");
    assert!(!take.app.playback.audio_behind);
    assert!(take.app.ui.status.contains("not responding"), "{}", take.app.ui.status);
    assert_eq!(take.discards(), synced, "nothing that was recorded is dropped");
    take.end();
}

/// Headphones that fail while they wake for the first time: the capture starts over when the
/// timeline starts to move, and never again.
#[test]
fn headphones_lost_while_they_wake_start_the_capture_over_only_once() {
    let mut take = Take::start(true);
    let synced = take.discards();
    take.step(10.4);
    assert_eq!((take.app.session.playhead(), take.discards()), (Tick::ZERO, synced), "premise: the picture waits");
    take.headset.lost.store(true, Ordering::Relaxed);
    take.step(10.5);
    assert_eq!(take.discards(), synced + 1, "playback goes on from here without sound");
    // the last frame before the retry, and the retry
    take.step(10.49 + AUDIO_RETRY_S);
    take.step(10.5 + AUDIO_RETRY_S);
    take.wake();
    take.step(11.3 + AUDIO_RETRY_S);
    assert!(take.app.session.playhead().seconds() > AUDIO_RETRY_S, "the playhead ran on while the headphones woke again");
    assert_eq!(take.discards(), synced + 1, "the second wake drops nothing");
    take.end();
}

/// A voice-over captures from where the sound starts: what the microphone took while the
/// headphones woke is dropped, or the take would land late.
#[test]
fn a_voice_over_captures_from_when_the_headphones_are_awake() {
    let mut take = Take::start(true);
    let synced = take.discards();
    take.step(10.4);
    assert_eq!(take.discards(), synced);
    take.wake();
    take.step(10.8);
    take.step(10.9);
    assert_eq!(take.discards(), synced + 1, "the capture starts over once, with the sound");
    take.end();
}

/// Headphones that never wake: the timeline stands until playback gives the device up, so the
/// capture starts over then, not when the wait for the headphones ends.
#[test]
fn a_first_wake_that_only_runs_out_starts_the_capture_over_when_the_timeline_moves() {
    let mut take = Take::start(true);
    let synced = take.discards();
    for now in [10.4, 11.6, 12.8] {
        take.step(now);
    }
    take.headset.waking.store(false, Ordering::Relaxed);
    for now in [12.9, 13.3, 13.7] {
        take.step(now);
        assert!(take.app.playback.audio_clock, "premise: no stall yet ({now})");
        assert_eq!((take.app.session.playhead(), take.discards()), (Tick::ZERO, synced), "the timeline still stands ({now})");
    }
    let given_up = 12.9 + AUDIO_STALL_S;
    take.step(given_up);
    assert!(!take.app.playback.audio_clock, "the device is given up");
    assert_eq!((take.app.session.playhead(), take.discards()), (Tick::ZERO, synced + 1), "the capture starts over as the timeline starts");
    take.step(given_up + 0.5);
    let shown = take.app.session.playhead().seconds();
    assert!((shown - 0.5).abs() < 0.1, "the timeline moves from its start: {shown}");
    assert_eq!(take.discards(), synced + 1, "and only once");
    take.end();
}

/// An output that pauses for less than a stall and then plays again: the microphone did not pause.
#[test]
fn an_output_that_pauses_in_the_middle_of_a_take_does_not_shift_it() {
    let mut take = Take::start(false);
    let synced = take.discards();
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(11.0);
    let before = take.headset.opens.load(Ordering::Relaxed);
    take.assert_in_step(11.5);
    take.wake();
    take.assert_in_step(11.6);
    take.headset.played.store(24_000, Ordering::Relaxed);
    take.assert_in_step(12.1);
    assert!(take.app.playback.audio_clock && !take.app.playback.audio_behind, "the sound is back");
    assert!(take.headset.opens.load(Ordering::Relaxed) > before, "with a new mix, from where the timeline got to");
    assert_eq!(take.discards(), synced, "nothing that was recorded is dropped");
    take.end();
}

/// An output that pauses and stays silent is given up without the timeline falling behind.
#[test]
fn an_output_that_stays_silent_in_the_middle_of_a_take_does_not_shift_it() {
    let mut take = Take::start(false);
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(11.0);
    take.assert_in_step(11.5);
    take.assert_in_step(11.6 + AUDIO_STALL_S);
    assert!(!take.app.playback.audio_clock, "premise: the output is given up");
    take.assert_in_step(13.5);
    take.end();
}

/// An output that never starts to play stalls: the take has been recording all that time.
#[test]
fn an_output_that_never_starts_in_a_take_does_not_shift_it() {
    let mut take = Take::start(false);
    take.assert_in_step(10.1);
    take.step(10.6);
    take.assert_in_step(10.1 + AUDIO_STALL_S);
    assert!(!take.app.playback.audio_clock, "premise: the output is given up");
    take.assert_in_step(12.0);
    take.end();
}

/// An output lost a while after the last frame shown, then failing to open again and again.
#[test]
fn an_output_that_keeps_failing_to_open_in_a_take_does_not_shift_it() {
    let mut take = Take::start(false);
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(11.0);
    take.headset.broken.store(true, Ordering::Relaxed);
    take.headset.lost.store(true, Ordering::Relaxed);
    let mut now = 11.25;
    take.assert_in_step(now);
    let opens = take.headset.opens.load(Ordering::Relaxed);
    for _ in 0..8 {
        now += AUDIO_RETRY_S + 0.01;
        take.assert_in_step(now);
    }
    assert!(take.headset.opens.load(Ordering::Relaxed) >= opens + 8, "premise: it was retried");
    take.end();
}

/// The interface may come round well after the first sound: what was said since then is kept.
#[test]
fn a_late_look_at_a_new_output_drops_only_what_came_before_its_first_sound() {
    let mut take = Take::start(false);
    take.headset.played.store(14_400, Ordering::Relaxed);
    take.step(10.36);
    // the capture began at 10.0, the 0.3 s of sound at 10.06
    let dropped = take.dropped.load(Ordering::Relaxed);
    assert!(dropped.abs_diff(2_880) <= 1, "dropped {dropped} frames");
    assert_eq!(take.app.session.voiceover.rec.as_ref().unwrap().capture_start, Tick::ZERO);
    take.end();
}

/// The same after headphones that woke: their first sound came before the pass that sees it.
#[test]
fn a_late_look_at_woken_headphones_keeps_what_was_said_since_they_sounded() {
    let mut take = Take::start(true);
    take.step(10.4);
    take.headset.waking.store(false, Ordering::Relaxed);
    take.headset.played.store(14_400, Ordering::Relaxed);
    take.step(10.8);
    let dropped = take.dropped.load(Ordering::Relaxed);
    assert!(dropped.abs_diff(24_000) <= 1, "dropped {dropped} frames");
    take.end();
}

/// Loop does not restart a take at the Out point: that dropped everything recorded.
#[test]
fn loop_does_not_start_a_voice_over_take_over() {
    let dir = std::env::temp_dir().join(format!("filmcraft-vo-loop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    session.execute("file.projectSettings.scratchDisks", json!({"captured": dir.to_string_lossy()})).unwrap();
    session.execute("markers.markIn", json!({"seconds": 1.0})).unwrap();
    session.execute("markers.markOut", json!({"seconds": 2.0})).unwrap();
    let discards = Arc::new(AtomicUsize::new(0));
    session.voiceover.input = Some(Box::new(Microphone(discards.clone(), Arc::default())));
    session.set_playhead(Tick::ZERO);
    session.execute("audio.voiceover.start", json!({})).unwrap();
    let out = session.voiceover.rec.as_ref().unwrap().punch_out.unwrap();
    let end = out.seconds() + session.prefs.voice_over.postroll_seconds;
    let ctx = egui::Context::default();
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    app.audio = None;
    app.playback.looping = true;
    app.set_now_for_test(10.0);
    app.play(1.0);
    app.end_preroll(10.0);
    for tenth in 1..=100 {
        let now = 10.0 + f64::from(tenth) / 10.0;
        app.set_now_for_test(now);
        let mut output = ctx.run_ui(egui::RawInput { time: Some(now), ..Default::default() }, |ui| app.advance_playback(ui.ctx()));
        output.textures_delta.clear();
        panels::voiceover::step(&mut app);
        if !app.session.voiceover.recording() {
            break;
        }
    }
    assert_eq!(discards.load(Ordering::Relaxed), 1, "the capture starts once");
    assert!(!app.session.voiceover.recording(), "the take ends by itself");
    assert!(app.session.playhead().seconds() > end - 0.2, "after the post-roll, not at the Out point");
    assert!(app.ui.status.contains("Voice-over recorded"), "{}", app.ui.status);
    let _ = std::fs::remove_dir_all(dir);
}

/// An output takes a while from opening to its first sound, and the microphone runs meanwhile: at
/// the start of a take the capture starts over with that sound, or the take would land late.
#[test]
fn a_take_captures_from_the_first_sound_of_an_output_that_opens_slowly() {
    let mut take = Take::start(false);
    let synced = take.discards();
    take.step(10.3);
    assert_eq!((take.app.session.playhead(), take.discards()), (Tick::ZERO, synced), "premise: nothing has played");
    take.headset.played.store(480, Ordering::Relaxed);
    take.step(10.6);
    assert_eq!(take.discards(), synced + 1, "what came before the first sound is not part of the take");
    take.headset.played.store(48_480, Ordering::Relaxed);
    take.step(11.6);
    let shown = take.app.session.playhead().seconds();
    assert!((shown - 1.0).abs() < 0.2, "a second after the capture started over the playhead shows {shown}");
    assert_eq!(take.discards(), synced + 1, "and only once");
    take.end();
}

/// The stream that brings the sound back after headphones woke mid-take takes a while to play:
/// the timeline moves on by that, and nothing recorded is dropped.
#[test]
fn a_slow_stream_after_a_wake_in_a_take_does_not_shift_it() {
    let mut take = Take::start(false);
    let synced = take.discards();
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(11.0);
    take.headset.waking.store(true, Ordering::Relaxed);
    take.assert_in_step(11.6);
    take.wake();
    take.assert_in_step(12.4);
    assert!(!take.app.playback.audio_behind, "premise: the mix is opened again");
    take.headset.played.store(480, Ordering::Relaxed);
    take.assert_in_step(12.7);
    take.headset.played.store(48_480, Ordering::Relaxed);
    take.assert_in_step(13.7);
    assert_eq!(take.discards(), synced, "nothing that was recorded is dropped");
    take.end();
}

/// The same for the stream a retry opens after the output was lost.
#[test]
fn a_slow_stream_after_a_retry_in_a_take_does_not_shift_it() {
    let mut take = Take::start(false);
    let synced = take.discards();
    take.headset.played.store(48_000, Ordering::Relaxed);
    take.assert_in_step(11.0);
    take.headset.lost.store(true, Ordering::Relaxed);
    take.step(11.01);
    assert!(!take.app.playback.audio_clock, "premise: the output is lost");
    take.assert_in_step(11.01 + AUDIO_RETRY_S);
    assert!(take.app.playback.audio_clock, "premise: the retry opened it");
    take.headset.played.store(480, Ordering::Relaxed);
    take.assert_in_step(11.31 + AUDIO_RETRY_S);
    take.headset.played.store(48_480, Ordering::Relaxed);
    take.assert_in_step(12.31 + AUDIO_RETRY_S);
    assert_eq!(take.discards(), synced, "nothing that was recorded is dropped");
    take.end();
}

/// A microphone that hears a voice: each second spoken has a level of its own, and what is captured stays until it is
/// read or dropped. The test says how many frames were spoken so far.
struct Talker {
    spoken: Arc<AtomicUsize>,
    taken: usize,
}

impl filmcraft_engine::voiceover::AudioInput for Talker {
    fn devices(&self) -> Vec<String> {
        vec!["Microphone".into()]
    }
    fn channels(&self, _: &str) -> u16 {
        1
    }
    fn start(&mut self, _: &str, sample_rate: u32) -> Result<filmcraft_engine::voiceover::InputFormat, String> {
        Ok(filmcraft_engine::voiceover::InputFormat { sample_rate, channels: 1 })
    }
    fn read(&mut self, frames: usize) -> Vec<Vec<f32>> {
        let spoken = self.spoken.load(Ordering::Relaxed);
        let voice = (self.taken..self.taken + frames).map(|i| if i < spoken { (i / 48_000 + 1) as f32 / 100.0 } else { 0.0 }).collect();
        self.taken += frames;
        vec![voice]
    }
    fn discard(&mut self) {
        self.taken = self.spoken.load(Ordering::Relaxed);
    }
    fn stop(&mut self) {}
}

/// A take recording from time 0 on a [`Talker`], by the wall clock from the host time 10 s.
struct Spoken {
    app: FilmcraftApp,
    ctx: egui::Context,
    spoken: Arc<AtomicUsize>,
    dir: std::path::PathBuf,
    now: f64,
}

impl Spoken {
    fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("filmcraft-vo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        session.execute("file.projectSettings.scratchDisks", json!({"captured": dir.to_string_lossy()})).unwrap();
        session.execute("audio.voiceover.settings", json!({"prerollSeconds": 0.0})).unwrap();
        let spoken = Arc::new(AtomicUsize::new(0));
        session.voiceover.input = Some(Box::new(Talker { spoken: spoken.clone(), taken: 0 }));
        session.set_playhead(Tick::ZERO);
        session.execute("audio.voiceover.start", json!({})).unwrap();
        let mut app = FilmcraftApp::new(session, &egui::Context::default());
        app.audio = None;
        app.set_now_for_test(10.0);
        app.play(1.0);
        app.end_preroll(10.0);
        Self { app, ctx: egui::Context::default(), spoken, dir, now: 10.0 }
    }

    /// Speak on for `seconds` while the app runs, ten passes a second.
    fn speak(&mut self, seconds: u32) {
        for _ in 0..seconds * 10 {
            self.now += 0.1;
            self.spoken.fetch_add(4_800, Ordering::Relaxed);
            self.app.set_now_for_test(self.now);
            let mut output = self.ctx.run_ui(egui::RawInput { time: Some(self.now), ..Default::default() }, |ui| self.app.advance_playback(ui.ctx()));
            output.textures_delta.clear();
        }
    }

    /// The placed take holds every one of the `seconds` spoken, each where it was said.
    fn assert_all_placed(mut self, seconds: usize, what: &str) {
        self.app.stop();
        assert!(!self.app.session.voiceover.recording(), "{what}: {}", self.app.ui.status);
        let file = std::fs::read_dir(&self.dir).unwrap().next().unwrap().unwrap().path();
        let bytes = std::fs::read(file).unwrap();
        let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let samples: Vec<f32> = bytes[data..].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        assert!(samples.len().abs_diff(seconds * 48_000) < 48_000 / 2, "{what}: {} s were placed", samples.len() as f64 / 48_000.0);
        for second in 0..seconds {
            let heard = samples[second * 48_000 + 24_000];
            assert!((heard - (second + 1) as f32 / 100.0).abs() < 1e-6, "{what}: at {second} s the take holds {heard}");
        }
        let sequence = self.app.session.active_sequence().unwrap();
        let item = self.app.session.project.items.values().find(|item| item.name.starts_with("Voice-over")).unwrap().id;
        let placed = sequence.audio_tracks.iter().flat_map(|t| &t.items).find(|clip| clip.item == item).unwrap();
        assert_eq!(placed.start, Tick::ZERO, "{what}: at the record point");
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A key that changes the speed, plays a range or jumps does not start a running take over, and is told so.
#[test]
fn a_key_during_a_voice_over_take_keeps_what_was_said() {
    let commands = [
        ("playback.forward", json!({})),
        ("playback.reverse", json!({})),
        ("playback.slowForward", json!({})),
        ("playback.slowReverse", json!({})),
        ("playback.inToOut", json!({})),
        ("playback.toOut", json!({})),
        ("playback.inToOutPreroll", json!({})),
        ("playhead.set", json!({"seconds": 1.0})),
        ("playhead.start", json!({})),
        ("playhead.end", json!({})),
        ("markers.goToNext", json!({})),
        ("audio.voiceover.sync", json!({})),
    ];
    for (command, params) in commands {
        let mut take = Spoken::start(command);
        take.speak(4);
        let ctx = egui::Context::default();
        let refused = crate::menus::invoke(&mut take.app, &ctx, command, params);
        assert!(refused.is_err(), "{command}: {refused:?}");
        take.speak(2);
        assert!(take.app.playback.playing && (take.app.playback.speed - 1.0).abs() < 1e-9, "{command}: the take runs on");
        take.assert_all_placed(6, command);
    }
}

/// A stopped take that waits for its track to be unlocked has nothing left to capture, so playback is free again.
#[test]
fn a_take_that_waits_to_be_placed_leaves_playback_free() {
    let mut take = Spoken::start("waiting");
    take.speak(2);
    let track = take.app.session.voiceover.rec.as_ref().unwrap().track.0;
    take.app.session.execute("timeline.setTrack", json!({"track": track, "locked": true})).unwrap();
    take.app.stop();
    assert!(take.app.session.voiceover.recording(), "the premise: the take waits");
    take.app.play(1.0);
    take.app.play(2.0);
    assert!((take.app.playback.speed - 2.0).abs() < 1e-9, "{}", take.app.ui.status);
    let _ = std::fs::remove_dir_all(&take.dir);
}

/// A panel that asks for playback itself, and the automation's `ui.playback`, leave a running take alone too.
#[test]
fn asking_for_playback_during_a_voice_over_take_keeps_what_was_said() {
    let mut take = Spoken::start("play");
    take.speak(4);
    take.app.play(2.0);
    take.speak(2);
    take.assert_all_placed(6, "play");
}

/// The keys that end a take still do: the source monitor's transport and a step place what was said.
#[test]
fn a_key_that_stops_a_voice_over_take_places_it() {
    for (command, params) in [("playback.toggle", json!({})), ("playhead.stepForward", json!({})), ("source.playback.play", json!({}))] {
        let mut take = Spoken::start(command);
        take.speak(4);
        let ctx = egui::Context::default();
        let _ = crate::menus::invoke(&mut take.app, &ctx, command, params);
        if take.app.session.voiceover.recording() {
            take.app.stop();
        }
        take.assert_all_placed(4, command);
    }
}

/// A panel that panics turns the transport off: the take is placed then, or the next play would start it over.
#[test]
fn a_panic_during_a_voice_over_take_keeps_what_was_said() {
    let mut take = Spoken::start("panic");
    take.speak(4);
    crate::control_holds::inject_panic(&mut take.app);
    let ctx = egui::Context::default();
    let mut frame = eframe::Frame::_new_kittest();
    let mut output = ctx.run_ui(egui::RawInput { time: Some(take.now), ..Default::default() }, |ui| {
        eframe::App::logic(&mut take.app, ui.ctx(), &mut frame);
        eframe::App::ui(&mut take.app, ui, &mut frame);
    });
    output.textures_delta.clear();
    assert!(take.app.ui_error.is_some(), "premise: the panel panicked");
    take.app.play(1.0);
    take.speak(1);
    take.assert_all_placed(4, "panic");
}
