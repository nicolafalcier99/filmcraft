use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::support::demo_session;
use filmcraft_engine::Session;
use filmcraft_engine::clip_ops::{source_sample_grid, source_view};
use filmcraft_project::ItemId;
use filmcraft_time::{FrameRate, Tick};
use filmcraft_ui_egui::{AudioOut, FilmcraftApp, dock::PanelKind, menus};
use serde_json::json;

fn app(item: u64) -> FilmcraftApp {
    let mut session = demo_session();
    session.execute("source.open", json!({"item":item})).unwrap();
    FilmcraftApp::new(session, &egui::Context::default())
}

#[test]
fn source_runs_pauses_seeks_and_does_not_edit_the_sequence() {
    let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app(5)
    });
    h.step();
    let before = h.state().session.project.to_json();
    let program = h.state().session.playhead();
    h.state_mut().play_source().unwrap();
    for _ in 0..8 {
        h.step();
    }
    assert!(h.state().session.state.source_playhead > Tick::from_seconds_f64(1.0));
    assert_eq!(h.state().session.playhead(), program);
    assert_eq!(h.state().session.project.to_json(), before);
    h.state_mut().session.execute("source.setPlayhead", json!({"seconds":8})).unwrap();
    h.step();
    h.step();
    assert!(h.state().session.state.source_playhead.seconds() >= 8.0);
    assert!(h.state().session.state.source_playhead.seconds() < 9.0);
    h.state_mut().stop_source();
    let stopped = h.state().session.state.source_playhead;
    h.step();
    h.step();
    assert_eq!(h.state().session.state.source_playhead, stopped);
}

#[test]
fn source_stops_at_end_restarts_and_stops_when_item_changes() {
    let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app(5)
    });
    h.step();
    h.state_mut().session.execute("source.setPlayhead", json!({"seconds":17.5})).unwrap();
    h.state_mut().play_source().unwrap();
    for _ in 0..8 {
        h.step();
    }
    assert!(!h.state().source_playback.clock.playing);
    assert!(h.state().session.state.source_playhead.seconds() < 18.0);
    h.state_mut().play_source().unwrap();
    assert_eq!(h.state().session.state.source_playhead, Tick::ZERO);
    h.state_mut().session.execute("source.open", json!({"item":6})).unwrap();
    h.step();
    assert!(!h.state().source_playback.clock.playing);
}

#[test]
fn space_targets_the_focused_monitor_and_output_is_exclusive() {
    let mut app = app(5);
    let ctx = egui::Context::default();
    app.ui.focused = PanelKind::Source;
    menus::invoke(&mut app, &ctx, "playback.toggle", json!({})).unwrap();
    assert!(app.source_playback.clock.playing);
    assert!(!app.playback.playing);
    menus::invoke(&mut app, &ctx, "playback.toggle", json!({"monitor":"program"})).unwrap();
    assert!(app.playback.playing);
    assert!(!app.source_playback.clock.playing);
    app.play_source().unwrap();
    assert!(!app.playback.playing);
    menus::invoke(&mut app, &ctx, "playback.stop", json!({})).unwrap();
    assert!(!app.source_playback.clock.playing);
}

type Fill = Box<dyn FnMut(&mut [f32], usize) + Send>;
struct Out {
    frames: Arc<AtomicU64>,
    fill: Arc<Mutex<Option<Fill>>>,
    stalled: bool,
}
impl AudioOut for Out {
    fn start(&mut self, fill: Fill) -> Result<u32, String> {
        self.frames.store(0, Ordering::SeqCst);
        *self.fill.lock().unwrap() = Some(fill);
        Ok(48_000)
    }
    fn stop(&mut self) {
        *self.fill.lock().unwrap() = None;
    }
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn played_frames(&self) -> Option<u64> {
        Some(if self.stalled { 0 } else { self.frames.fetch_add(4_800, Ordering::SeqCst) + 4_800 })
    }
}

#[test]
fn audio_source_outputs_sound_and_uses_the_device_clock() {
    let frames = Arc::new(AtomicU64::new(0));
    let fill = Arc::new(Mutex::new(None));
    let mut app = app(11);
    app.audio = Some(Box::new(Out { frames, fill: fill.clone(), stalled: false }));
    let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app
    });
    h.step();
    h.state_mut().play_source().unwrap();
    for _ in 0..8 {
        h.step();
    }
    assert!(h.state().source_playback.clock.audio_clock);
    assert!(h.state().session.state.source_playhead.seconds() > 0.2);
    let mut heard = false;
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        let mut buffer = vec![0.0; 960];
        if let Some(f) = fill.lock().unwrap().as_mut() {
            f(&mut buffer, 2);
        }
        heard |= buffer.iter().any(|x| x.abs() > 0.001);
        if heard {
            break;
        }
    }
    assert!(heard, "the audio callback must produce non-silent source samples");
    h.state_mut().stop_source();
}

#[test]
fn stalled_source_audio_falls_back_to_wall_clock() {
    let mut app = app(11);
    app.audio = Some(Box::new(Out { frames: Arc::new(AtomicU64::new(0)), fill: Arc::new(Mutex::new(None)), stalled: true }));
    let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app
    });
    h.step();
    h.state_mut().play_source().unwrap();
    for _ in 0..16 {
        h.step();
    }
    assert!(!h.state().source_playback.clock.audio_clock);
    assert!(h.state().session.state.source_playhead.seconds() > 1.5);
    h.state_mut().stop_source();
}

#[test]
fn source_range_playback_stops_at_out_and_loop_restarts_without_program_playback() {
    let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app(5)
    });
    h.step();
    let rate = filmcraft_engine::clip_ops::source_view(&h.state().session, filmcraft_engine::project::ItemId(5)).unwrap().rate;
    let (start, out) = (rate.tick_of(24), rate.tick_of(47));
    h.state_mut().session.execute("project.setMarks", json!({"item":5,"in":start.0,"out":out.0})).unwrap();
    h.state_mut().ui.focused = PanelKind::Source;
    let before = h.state().session.project.to_json();
    let program = h.state().session.playhead();
    let ctx = h.ctx.clone();
    menus::invoke(h.state_mut(), &ctx, "playback.inToOut", json!({})).unwrap();
    assert_eq!(h.state().session.state.source_playhead, start);
    for _ in 0..10 {
        h.step();
    }
    assert!(!h.state().source_playback.clock.playing);
    assert_eq!(h.state().session.state.source_playhead, out);
    assert!(!h.state().playback.playing);
    assert_eq!(h.state().session.playhead(), program);
    menus::invoke(h.state_mut(), &ctx, "playback.loop", json!({})).unwrap();
    menus::invoke(h.state_mut(), &ctx, "playback.inToOut", json!({})).unwrap();
    for _ in 0..20 {
        h.step();
        assert!(h.state().source_playback.clock.playing);
        let t = h.state().session.state.source_playhead;
        assert!(t >= start && t <= out);
    }
    assert_eq!(h.state().session.project.to_json(), before);
    assert!(!h.state().playback.playing);
    h.state_mut().stop_source();
}
#[test]
fn a_single_frame_source_range_starts_at_the_marked_last_frame() {
    let mut h = crate::support::harness().with_step_dt(0.1).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app(5)
    });
    // Keep the stepped clock ahead of slow first-frame host/font initialization.
    const START: f64 = 10_000.0;
    h.input_mut().time = Some(START);
    h.step();
    let v = source_view(&h.state().session, ItemId(5)).unwrap();
    let last = v.rate.snap(v.end - v.rate.frame_duration());
    h.state_mut().session.execute("project.setMarks", json!({"item":5,"in":last.0,"out":last.0})).unwrap();
    h.state_mut().play_source_range(false, false).unwrap();
    assert_eq!(h.state().session.state.source_playhead, last);
    // RawInput::time overrides the harness clock. Advance it explicitly: sleeping with
    // START held fixed freezes now() when the host clock's offset was captured earlier.
    for step in 1..=200 {
        if !h.state().source_playback.clock.playing {
            break;
        }
        h.input_mut().time = Some(START + f64::from(step) * 0.1);
        h.step();
    }
    assert!(!h.state().source_playback.clock.playing);
    assert_eq!(h.state().session.state.source_playhead, last);
}

#[test]
fn j_and_l_shuttle_the_source_both_ways_and_double_the_speed() {
    let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app(5)
    });
    h.step();
    h.state_mut().ui.focused = PanelKind::Source;
    let before = h.state().session.project.to_json();
    let program = h.state().session.playhead();
    let ctx = h.ctx.clone();
    for speed in [1.0, 2.0, 4.0, 8.0, 8.0] {
        let r = menus::invoke(h.state_mut(), &ctx, "playback.forward", json!({})).unwrap();
        assert_eq!(r["speed"], speed);
    }
    // J while running forward turns around at normal speed, then runs backward to the first frame
    h.state_mut().session.execute("source.setPlayhead", json!({"seconds":2})).unwrap();
    assert_eq!(menus::invoke(h.state_mut(), &ctx, "playback.reverse", json!({})).unwrap()["speed"], -1.0);
    let at = h.state().session.state.source_playhead;
    h.step();
    h.step();
    assert!(h.state().session.state.source_playhead < at, "J plays the Source backward");
    assert!(!h.state().source_playback.clock.audio_clock, "with no audio output the wall clock drives");
    assert_eq!(menus::invoke(h.state_mut(), &ctx, "playback.reverse", json!({})).unwrap()["speed"], -2.0);
    for _ in 0..8 {
        h.step();
    }
    assert!(!h.state().source_playback.clock.playing);
    assert_eq!(h.state().session.state.source_playhead, Tick::ZERO);
    assert_eq!(menus::invoke(h.state_mut(), &ctx, "playback.slowForward", json!({})).unwrap()["speed"], 0.25);
    menus::invoke(h.state_mut(), &ctx, "playback.stop", json!({})).unwrap();
    assert!(!h.state().source_playback.clock.playing);
    assert_eq!(h.state().session.playhead(), program);
    assert!(!h.state().playback.playing);
    assert_eq!(h.state().session.project.to_json(), before);
}

/// A Source monitor session of the demo project's active sequence, with `Out` as the audio device.
fn sequence_in_source(prepare: impl FnOnce(&mut Session)) -> (FilmcraftApp, Arc<Mutex<Option<Fill>>>) {
    let mut session = demo_session();
    prepare(&mut session);
    let seq = session.state.active_sequence.expect("a sequence").0;
    session.execute("source.open", json!({"item": seq})).unwrap();
    let fill = Arc::new(Mutex::new(None));
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    app.audio = Some(Box::new(Out { frames: Arc::new(AtomicU64::new(0)), fill: fill.clone(), stalled: false }));
    (app, fill)
}

#[test]
fn a_sequence_with_sound_plays_in_the_source_monitor_through_the_device() {
    let (app, fill) = sequence_in_source(|_| {});
    let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app
    });
    h.step();
    h.state_mut().play_source().unwrap();
    for _ in 0..4 {
        h.step();
    }
    assert!(h.state().source_playback.clock.playing);
    assert!(h.state().source_playback.clock.audio_clock, "the sequence's sound drives the clock");
    assert!(fill.lock().unwrap().is_some(), "the sequence's sound reaches the output");
    h.state_mut().stop_source();
}

#[test]
fn a_sequence_without_sound_plays_in_the_source_monitor_without_starting_the_output() {
    let (app, fill) = sequence_in_source(|s| {
        s.execute("file.newSequence", json!({"name": "Silent", "width": 1280, "height": 720, "fps": 24})).unwrap();
        let picture = s.project.items.values().find(|i| i.as_media().is_some_and(|m| m.info.video.is_some())).expect("a picture item").id.0;
        s.execute("timeline.place", json!({"item": picture, "track": "V1", "time": 0, "insert": false, "audio": false})).unwrap();
    });
    let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app
    });
    h.step();
    h.state_mut().play_source().unwrap();
    for _ in 0..4 {
        h.step();
    }
    assert!(h.state().source_playback.clock.playing);
    assert!(!h.state().source_playback.clock.audio_clock);
    assert!(fill.lock().unwrap().is_none(), "no sound, so no output stream");
    h.state_mut().stop_source();
}

/// A Source that counts in audio samples, where a frame can start between two of them: the arrow keys still go one
/// frame at a time, and Play at the end starts over.
#[test]
fn stepping_a_source_counted_in_samples_reaches_every_frame_and_play_at_the_end_starts_over() {
    // a 44.1 kHz sound alone at 23.976 fps, and a picture at 29.97 fps with Audio Time Units on
    for (item, sample_rate, rate, units) in [(11, Some(44_100), FrameRate::FPS_23_976, false), (5, None, FrameRate::FPS_29_97, true)] {
        let mut app = app(item);
        let project = Arc::make_mut(&mut app.session.project);
        let media = project.item_mut(ItemId(item)).and_then(|i| i.as_media_mut()).unwrap();
        media.interpret.frame_rate = Some(rate);
        if let Some(sample_rate) = sample_rate {
            media.info.audio_streams[0].sample_rate = sample_rate;
        }
        app.session.execute("prefs.set", json!({"key":"audio.timeUnitsInSource","value":units})).unwrap();
        assert!(source_sample_grid(&app.session, ItemId(item)).is_some(), "setup: {item} counts in samples");
        app.session.execute("source.setPlayhead", json!({"time":0})).unwrap();
        app.ui.focused = PanelKind::Source;
        let ctx = egui::Context::default();
        let frame = |app: &FilmcraftApp| rate.frame_at(app.session.state.source_playhead);
        for n in 1..=12 {
            menus::invoke(&mut app, &ctx, "playhead.stepForward", json!({})).unwrap();
            assert_eq!(frame(&app), n, "item {item}: forward");
        }
        for n in (0..12).rev() {
            menus::invoke(&mut app, &ctx, "playhead.stepBack", json!({})).unwrap();
            assert_eq!(frame(&app), n, "item {item}: back");
        }
        assert_eq!(app.session.state.source_playhead, Tick::ZERO);

        // played to the end, the playhead rests on the last frame, and Play starts again
        let view = source_view(&app.session, ItemId(item)).unwrap();
        let near_end = view.end - rate.frame_duration() * 3;
        app.session.execute("source.setPlayhead", json!({"time":near_end.0})).unwrap();
        let mut h = crate::support::harness().with_step_dt(0.25).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
            filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
            app
        });
        h.step();
        h.state_mut().play_source().unwrap();
        for _ in 0..16 {
            h.step();
        }
        assert!(!h.state().source_playback.clock.playing, "item {item}: stopped at the end");
        let rest = h.state().session.state.source_playhead;
        assert_eq!(rate.frame_at(rest), rate.frame_at(view.end - rate.frame_duration()), "item {item}: rests on the last frame");
        h.state_mut().play_source().unwrap();
        assert_eq!(h.state().session.state.source_playhead, Tick::ZERO, "item {item}: starts over");
        h.state_mut().stop_source();
    }
}

/// The Source volume is of the monitor, not of a clip: at the bottom every source clip is silent, a change is heard in the
/// sound that already plays, and the project and the Program monitor do not take it.
#[test]
fn the_source_volume_turns_down_every_source_clip_and_nothing_else() {
    let fill: Arc<Mutex<Option<Fill>>> = Arc::new(Mutex::new(None));
    let mut app = app(11);
    app.audio = Some(Box::new(Out { frames: Arc::new(AtomicU64::new(0)), fill: fill.clone(), stalled: false }));
    let mut h = crate::support::harness().with_step_dt(0.01).with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        app
    });
    h.step();
    let before = h.state().session.project.to_json();
    // the loudest sample of the next buffers, once the reader ahead has some
    let peak = || {
        (0..40).fold(0.0_f32, |loudest, _| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let mut buffer = vec![0.0; 960];
            if let Some(f) = fill.lock().unwrap().as_mut() {
                f(&mut buffer, 2);
            }
            buffer.iter().fold(loudest, |a, x| a.max(x.abs()))
        })
    };
    let set = |h: &mut egui_kittest::Harness<'static, FilmcraftApp>, db: f64| {
        h.state_mut().session.execute("prefs.set", json!({"key": "audio.sourceVolume", "value": db})).unwrap();
        h.step();
    };
    set(&mut h, -60.0);
    for item in [11, 5] {
        h.state_mut().session.execute("source.open", json!({"item": item})).unwrap();
        h.step();
        h.state_mut().play_source().unwrap();
        h.step();
        assert_eq!(peak(), 0.0, "clip {item} is silent");
    }
    set(&mut h, 0.0);
    assert!(peak() > 0.001, "turned up while it plays");
    set(&mut h, -60.0);
    h.state_mut().stop_source();
    h.state_mut().session.execute("playhead.set", json!({"seconds": 1.0})).unwrap();
    let ctx = h.ctx.clone();
    menus::invoke(h.state_mut(), &ctx, "playback.toggle", json!({"monitor": "program"})).unwrap();
    // its sound starts a few frames after Play
    let heard = (0..20).any(|_| {
        h.step();
        peak() > 0.001
    });
    assert!(heard, "the Program monitor keeps its own level");
    assert_eq!(h.state().session.project.to_json(), before);
}

/// A 4 s stereo sound that rises steadily from silence, so what is heard tells where in the file it comes from, which way
/// the file is read and how fast.
fn ramp_session() -> (Session, ItemId) {
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"width":16,"height":16})).unwrap();
    let frames: Vec<f32> = (0..192_000).flat_map(|i| [0.8 * i as f32 / 192_000.0; 2]).collect();
    let bytes: Arc<[u8]> = filmcraft_engine::previews::write_wav_f32(&frames, 48_000).into();
    let item = filmcraft_engine::commands::import_bytes(&mut session, "/ramp.wav", bytes, None).unwrap();
    (session, item)
}

/// Twenty blocks of what the output is given, the left channel only, at the pace a device takes them.
fn take(fill: &Arc<Mutex<Option<Fill>>>) -> Vec<f32> {
    let mut heard = Vec::new();
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut block = vec![0.0; 2048];
        (fill.lock().unwrap().as_mut().expect("the output is open"))(&mut block, 2);
        heard.extend(block.iter().step_by(2));
    }
    heard
}

/// J and L in the Source monitor sound as they do in the Program monitor: both ways from 0.5x to 4x, and nothing at the
/// speeds the Program monitor is silent at. A speed change while playing changes the sound.
fn hear_every_speed(mut session: Session, item: ItemId) {
    session.execute("source.open", json!({"item":item.0})).unwrap();
    let fill: Arc<Mutex<Option<Fill>>> = Arc::new(Mutex::new(None));
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    app.audio = Some(Box::new(Out { frames: Arc::new(AtomicU64::new(0)), fill: fill.clone(), stalled: false }));
    // the ramp's rise over the frames taken at normal speed
    let normal = 0.8 * 20_480.0 / 192_000.0;
    for speed in [1.0, 2.0, 4.0, 0.5, -1.0, -2.0, -4.0, -0.5_f64] {
        app.session.execute("source.setPlayhead", json!({"seconds":2})).unwrap();
        app.shuttle_source(speed).unwrap();
        assert!(app.source_playback.clock.audio_clock, "{speed}x: the sound drives the clock");
        let heard = take(&fill);
        assert!((heard[0] - 0.4).abs() < 0.03, "{speed}x starts at the playhead: {}", heard[0]);
        let rise = f64::from(heard[heard.len() - 1] - heard[0]) / normal;
        assert!((rise / speed - 1.0).abs() < 0.3, "{speed}x: heard moving at {rise}x");
    }
    for speed in [0.25, -0.25, 8.0, -8.0] {
        app.shuttle_source(speed).unwrap();
        assert!(app.source_playback.clock.playing);
        assert!(!app.source_playback.clock.audio_clock, "{speed}x is silent, as in the Program monitor");
        assert!(fill.lock().unwrap().is_none(), "{speed}x: the sound of the last speed is gone");
    }
    app.stop_source();
}

#[test]
fn a_source_clip_is_heard_at_shuttle_speeds_and_backward() {
    let (session, item) = ramp_session();
    hear_every_speed(session, item);
}

#[test]
fn a_sequence_in_the_source_monitor_is_heard_at_shuttle_speeds_and_backward() {
    let (mut session, item) = ramp_session();
    session.execute("timeline.place", json!({"item":item.0,"audioTrack":"A1","seconds":0.0})).unwrap();
    let sequence = session.state.active_sequence.unwrap();
    hear_every_speed(session, sequence);
}

/// Backward through a subclip ends in silence at its first frame: the parent's sound before it is not part of it.
#[test]
fn a_subclip_played_backward_is_silent_before_its_start() {
    let (mut session, item) = ramp_session();
    let second = filmcraft_time::TICKS_PER_SECOND;
    let sub = session.execute("clip.makeSubclip", json!({"item":item.0,"start":2 * second,"end":3 * second})).unwrap()["item"].as_u64().unwrap();
    session.execute("source.open", json!({"item":sub})).unwrap();
    let fill: Arc<Mutex<Option<Fill>>> = Arc::new(Mutex::new(None));
    let mut app = FilmcraftApp::new(session, &egui::Context::default());
    app.audio = Some(Box::new(Out { frames: Arc::new(AtomicU64::new(0)), fill: fill.clone(), stalled: false }));
    let view = source_view(&app.session, ItemId(sub)).unwrap();
    // 0.2 s after the start: the first 9600 frames are the subclip's, the rest lies before it
    app.session.execute("source.setPlayhead", json!({"time": view.start.0 + second / 5})).unwrap();
    app.shuttle_source(-1.0).unwrap();
    let heard = take(&fill);
    assert!(heard[0] > 0.3, "the subclip is heard: {}", heard[0]);
    assert!(heard[12_000..].iter().all(|x| *x == 0.0), "nothing from before the subclip");
    app.stop_source();
}
