//! #4655: Step 1 Frame and Go to Edit Point stop playback where they land.
//!
//! `Session::execute` moved the playhead, but the UI's playback clock stayed on, so
//! `advance_playback` recomputed the playhead from its running anchor on the next pass and
//! overwrote the step. These commands now stop the transport on the frame they chose, as in
//! Premiere Pro.

use egui_kittest::Harness;
use filmcraft_engine::Session;
use filmcraft_ui_egui::{FilmcraftApp, menus};
use serde_json::json;

/// A demo project with the playhead on frame 24 and playback running.
fn playing() -> Harness<'static, FilmcraftApp> {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let rate = session.sequence_rate();
    session.set_playhead(rate.tick_of(24));
    let mut harness = crate::support::harness().with_size(egui::vec2(1280.0, 800.0)).with_step_dt(1.0 / 60.0).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        FilmcraftApp::new(session, &cc.egui_ctx)
    });
    harness.step();
    harness.state_mut().play(1.0);
    harness.step();
    assert!(harness.state().playback.playing, "playback is running before the key");
    harness
}

/// The step keys stop playback and keep the frame they chose.
#[test]
fn stepping_the_playhead_stops_playback() {
    for (command, frames) in [("playhead.stepForward", 1), ("playhead.stepBack", -1)] {
        let mut harness = playing();
        let ctx = harness.ctx.clone();
        let rate = harness.state().session.sequence_rate();
        let want = rate.tick_of(rate.frame_at(harness.state().session.playhead()) + frames);
        menus::invoke(harness.state_mut(), &ctx, command, json!({})).expect(command);
        assert!(!harness.state().playback.playing, "{command} stops playback");
        assert_eq!(harness.state().session.playhead(), want, "{command} lands on its frame");
        // The bug: a running clock overwrote the step on the next pass.
        harness.step();
        assert_eq!(harness.state().session.playhead(), want, "{command} keeps its frame on the next pass");
    }
    // Settings ▸ Playback ▸ Step forward/back many.
    for (command, direction) in [("playhead.stepForward5", 1), ("playhead.stepBack5", -1)] {
        let mut harness = playing();
        let ctx = harness.ctx.clone();
        let rate = harness.state().session.sequence_rate();
        let n = i64::from(harness.state().session.prefs.playback.step_many_frames) * direction;
        let want = rate.tick_of(rate.frame_at(harness.state().session.playhead()) + n);
        menus::invoke(harness.state_mut(), &ctx, command, json!({})).expect(command);
        assert!(!harness.state().playback.playing, "{command} stops playback");
        assert_eq!(harness.state().session.playhead(), want, "{command} lands on its frame");
        harness.step();
        assert_eq!(harness.state().session.playhead(), want, "{command} keeps its frame on the next pass");
    }
    // Go to Edit Point: the demo's next edit is ahead of frame 24, its previous one behind it.
    for (command, forward) in [("playhead.nextEdit", true), ("playhead.prevEdit", false)] {
        let mut harness = playing();
        let ctx = harness.ctx.clone();
        let start = harness.state().session.playhead();
        menus::invoke(harness.state_mut(), &ctx, command, json!({})).expect(command);
        assert!(!harness.state().playback.playing, "{command} stops playback");
        let landed = harness.state().session.playhead();
        assert!(if forward { landed > start } else { landed < start }, "{command} moved the playhead: {landed:?}");
        harness.step();
        assert_eq!(harness.state().session.playhead(), landed, "{command} keeps its frame on the next pass");
    }
}

/// A step while stopped is unchanged: there is no transport to stop.
#[test]
fn stepping_while_stopped_leaves_the_transport_alone() {
    let mut session = Session::default();
    session.execute("file.openDemoProject", json!({})).unwrap();
    let rate = session.sequence_rate();
    session.set_playhead(rate.tick_of(24));
    let mut harness = crate::support::harness().with_size(egui::vec2(1280.0, 800.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        FilmcraftApp::new(session, &cc.egui_ctx)
    });
    harness.step();
    let ctx = harness.ctx.clone();
    menus::invoke(harness.state_mut(), &ctx, "playhead.stepForward", json!({})).unwrap();
    assert!(!harness.state().playback.playing);
    assert_eq!(harness.state().session.playhead(), rate.tick_of(25));
}

crate::support::driver!(PictureDriver);

/// After a click on the Program picture the arrows step the playhead, as after a click on the scrub bar: with no tool
/// on the picture taking them as nudges, they are the app's step keys, not swallowed by the picture.
#[test]
fn arrows_step_the_playhead_after_a_click_on_the_program_picture() {
    use crate::support::{Drive, Launch};
    let mut d = PictureDriver::demo();
    let rate = d.app().session.sequence_rate();
    d.app().session.set_playhead(rate.tick_of(24));
    d.frames(2);
    let els = d.ok("ui.elements", json!({"prefix": "program.picture"}));
    let el = els.as_array().expect("elements").iter().find(|e| e["id"] == "program.picture").expect("the Program picture").clone();
    let r: Vec<f64> = el["rect"].as_array().expect("rect").iter().filter_map(serde_json::Value::as_f64).collect();
    d.ok("ui.click", json!({"x": r[0] + r[2] / 2.0, "y": r[1] + r[3] / 2.0}));
    d.frames(2);
    let p0 = d.app().session.playhead();
    let frame = |d: &mut PictureDriver| rate.frame_at(d.app().session.playhead()) - rate.frame_at(p0);
    d.ok("ui.key", json!({"key": "ArrowRight"}));
    d.frames(2);
    assert_eq!(frame(&mut d), 1, "Right steps one frame after a click on the picture");
    d.ok("ui.key", json!({"key": "ArrowLeft"}));
    d.frames(2);
    assert_eq!(frame(&mut d), 0, "Left steps back");
    d.ok("ui.key", json!({"key": "Shift+ArrowRight"}));
    d.frames(2);
    let many = i64::from(d.app().session.prefs.playback.step_many_frames);
    assert_eq!(frame(&mut d), many, "Shift+Right steps many frames");
}
