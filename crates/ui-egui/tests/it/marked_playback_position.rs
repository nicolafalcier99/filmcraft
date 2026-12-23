use crate::support::demo_session;
use filmcraft_time::Tick;
use filmcraft_ui_egui::{FilmcraftApp, menus};
use serde_json::json;

#[test]
fn program_range_playback_rests_on_inclusive_out_frame() {
    let mut session = demo_session();
    let rate = session.sequence_rate();
    let out = rate.tick_of(24);
    let fd = rate.frame_duration();
    session.execute("markers.markIn", json!({"time": 0})).unwrap();
    session.execute("markers.markOut", json!({"time": out.0})).unwrap();

    let mut harness = crate::support::harness().with_size(egui::vec2(1280.0, 800.0)).with_step_dt(0.25).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        FilmcraftApp::new(session, &egui::Context::default())
    });
    harness.step();
    let ctx = harness.ctx.clone();

    for command in ["playback.inToOut", "playback.toOut"] {
        harness.state_mut().session.set_playhead(Tick::ZERO);
        menus::invoke(harness.state_mut(), &ctx, command, json!({"monitor": "program"})).unwrap();
        assert_eq!(harness.state().playback.stop_at, Some(out + fd));
        assert_eq!(harness.state().playback.rest_at, Some(out));
        for _ in 0..40 {
            harness.step();
            if !harness.state().playback.playing {
                break;
            }
        }
        assert!(!harness.state().playback.playing, "{command} did not stop");
        assert_eq!(harness.state().session.playhead(), out, "{command} must rest on Out");
        assert_eq!(harness.state().playback.rest_at, None);
    }

    // Ordinary end-of-sequence playback still rests on the last visible frame.
    let duration = harness.state().session.active_sequence().unwrap().duration();
    harness.state_mut().session.set_playhead(duration - rate.tick_of(6));
    menus::invoke(harness.state_mut(), &ctx, "playback.forward", json!({"monitor": "program"})).unwrap();
    for _ in 0..40 {
        harness.step();
        if !harness.state().playback.playing {
            break;
        }
    }
    assert!(!harness.state().playback.playing);
    assert_eq!(harness.state().session.playhead(), duration - fd);

    // The deliberately extended preroll/postroll command is not snapped to Out.
    menus::invoke(harness.state_mut(), &ctx, "playback.inToOutPreroll", json!({"monitor": "program"})).unwrap();
    let post = Tick::from_seconds_f64(harness.state().session.prefs.playback.postroll_seconds);
    assert!(post > Tick::ZERO);
    assert_eq!(harness.state().playback.stop_at, Some(out + fd + post));
    assert_eq!(harness.state().playback.rest_at, None);
    harness.state_mut().stop();
}

#[test]
fn switching_loop_off_after_a_round_still_stops_marked_playback_at_out() {
    let mut session = demo_session();
    let rate = session.sequence_rate();
    let out = rate.tick_of(24);
    session.execute("markers.markIn", json!({"time": 0})).unwrap();
    session.execute("markers.markOut", json!({"time": out.0})).unwrap();

    let mut harness = crate::support::harness().with_size(egui::vec2(1280.0, 800.0)).with_step_dt(0.25).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        FilmcraftApp::new(session, &egui::Context::default())
    });
    harness.step();
    let ctx = harness.ctx.clone();
    harness.state_mut().session.set_playhead(Tick::ZERO);
    harness.state_mut().playback.looping = true;
    menus::invoke(harness.state_mut(), &ctx, "playback.inToOut", json!({"monitor": "program"})).unwrap();
    let mut restarted = false;
    for _ in 0..40 {
        let before = harness.state().session.playhead();
        harness.step();
        if harness.state().session.playhead() < before {
            restarted = true;
            break;
        }
    }
    assert!(restarted, "the loop never came round");
    harness.state_mut().playback.looping = false;
    for _ in 0..40 {
        harness.step();
        if !harness.state().playback.playing {
            break;
        }
    }
    assert!(!harness.state().playback.playing, "playback ran past Out");
    assert_eq!(harness.state().session.playhead(), out);
}

#[test]
fn shuttle_after_marked_playback_plays_past_out() {
    let mut session = demo_session();
    let rate = session.sequence_rate();
    let mark_in = rate.tick_of(24);
    let out = rate.tick_of(48);
    session.execute("markers.markIn", json!({"time": mark_in.0})).unwrap();
    session.execute("markers.markOut", json!({"time": out.0})).unwrap();

    let mut harness = crate::support::harness().with_size(egui::vec2(1280.0, 800.0)).with_step_dt(0.25).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        FilmcraftApp::new(session, &egui::Context::default())
    });
    harness.step();
    let ctx = harness.ctx.clone();
    let duration = harness.state().session.active_sequence().unwrap().duration();
    assert!(duration > out + rate.tick_of(48), "the demo sequence leaves room to play past Out");

    for command in ["playback.inToOut", "playback.toOut"] {
        harness.state_mut().session.set_playhead(mark_in);
        menus::invoke(harness.state_mut(), &ctx, command, json!({"monitor": "program"})).unwrap();
        assert!(harness.state().playback.stop_at.is_some(), "{command} arms its stop");
        harness.step();
        harness.step();
        // J, then L: free shuttling, no longer bound by the marked range
        menus::invoke(harness.state_mut(), &ctx, "playback.reverse", json!({"monitor": "program"})).unwrap();
        harness.step();
        menus::invoke(harness.state_mut(), &ctx, "playback.forward", json!({"monitor": "program"})).unwrap();
        assert!(harness.state().playback.speed > 0.0);
        assert_eq!(harness.state().playback.stop_at, None, "{command}: L keeps no stop");
        assert_eq!(harness.state().playback.rest_at, None, "{command}: L keeps no resting frame");
        for _ in 0..40 {
            harness.step();
            if !harness.state().playback.playing || harness.state().session.playhead() > out {
                break;
            }
        }
        assert!(harness.state().playback.playing, "{command}: L stopped by itself");
        assert!(harness.state().session.playhead() > out, "{command}: L must play past Out");
        harness.state_mut().stop();
    }
}
