//! The Source monitor: the zoom belongs to the clip on show, the wheel zooms with a key held, In and Out can be cleared
//! from the transport bar, and a clip clicked in the Timeline brings Effect Controls forward.

use super::support::step_repaint as step;
use egui_kittest::Harness;
use filmcraft_engine::Session;
use filmcraft_time::Tick;
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::dock::{LayoutExt, PanelKind};
use serde_json::json;

/// The demo project with `item` open in the Source monitor.
fn harness(item: u64) -> Harness<'static, FilmcraftApp> {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.execute("source.open", json!({"item":item})).unwrap();
    let mut h = crate::support::harness().with_size(egui::vec2(1600.0, 980.0)).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        FilmcraftApp::new(s, &egui::Context::default())
    });
    settle(&mut h);
    h
}

fn settle(h: &mut Harness<'static, FilmcraftApp>) {
    for _ in 0..4 {
        step(h);
    }
}

fn rect(h: &Harness<'static, FilmcraftApp>, id: &str) -> egui::Rect {
    let tree = craft::ui::runtime::windows::WindowHost::of(&h.ctx).access_tree_view(egui::ViewportId::ROOT).expect("access tree");
    match tree.find_key(id).as_slice() {
        [node] => tree.bounds_of(*node).unwrap_or_else(|| panic!("no bounds for {id}")),
        nodes => panic!("expected one element for {id}, found {}", nodes.len()),
    }
}

fn click(h: &mut Harness<'static, FilmcraftApp>, pos: egui::Pos2) {
    h.input_mut().events.push(egui::Event::PointerMoved(pos));
    step(h);
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        step(h);
    }
    settle(h);
}

/// Three wheel moves up at `pos` with `modifiers` held: a mouse's notches or a trackpad's points.
fn wheel(h: &mut Harness<'static, FilmcraftApp>, pos: egui::Pos2, modifiers: egui::Modifiers, unit: egui::MouseWheelUnit) {
    let step_up = if unit == egui::MouseWheelUnit::Line { 1.0 } else { 17.5 };
    h.input_mut().events.push(egui::Event::PointerMoved(pos));
    h.input_mut().events.push(egui::Event::ModifiersChanged(modifiers));
    settle(h);
    for _ in 0..3 {
        h.input_mut().events.push(egui::Event::MouseWheel {
            unit,
            delta: egui::vec2(0.0, step_up),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        });
        step(h);
    }
    for _ in 0..30 {
        step(h);
    }
    h.input_mut().events.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
}

fn key_wheels() -> [(egui::Modifiers, egui::MouseWheelUnit); 4] {
    use egui::MouseWheelUnit::{Line, Point};
    let ctrl = egui::Modifiers { ctrl: true, ..egui::Modifiers::NONE };
    [(ctrl, Line), (ctrl, Point), (egui::Modifiers::ALT, Line), (egui::Modifiers::ALT, Point)]
}

#[test]
fn another_clip_opens_in_the_source_monitor_shown_whole() {
    let mut h = harness(5);
    let view = &mut h.state_mut().ui.source;
    (view.time_zoom, view.zoom, view.pan) = (Some([0.25, 0.5]), Some(2.0), [30.0, 10.0]);
    settle(&mut h);
    assert!(h.state().ui.source.time_zoom.is_some(), "the zoom holds while the clip stays");

    h.state_mut().session.execute("source.open", json!({"item":6})).unwrap();
    settle(&mut h);
    let view = &h.state().ui.source;
    assert_eq!((view.time_zoom, view.zoom, view.pan), (None, None, [0.0, 0.0]));
}

#[test]
fn the_wheel_with_ctrl_or_option_zooms_the_source_picture() {
    for (modifiers, unit) in key_wheels() {
        let mut h = harness(5);
        h.state_mut().ui.source.zoom = Some(0.25);
        settle(&mut h);
        let picture = rect(&h, "panel.Source").center() - egui::vec2(0.0, 60.0);
        wheel(&mut h, picture, modifiers, unit);
        let zoom = h.state().ui.source.zoom;
        assert!(zoom.is_some_and(|z| z > 0.26), "{modifiers:?} {unit:?} did not zoom the picture: {zoom:?}");
    }
}

#[test]
fn the_wheel_with_ctrl_or_option_zooms_the_source_waveform() {
    for (modifiers, unit) in key_wheels() {
        let mut h = harness(5);
        h.state_mut().ui.source.display = filmcraft_ui_egui::state::DisplayMode::AudioWaveform;
        settle(&mut h);
        let wave = rect(&h, "source.waveform").center();
        wheel(&mut h, wave, modifiers, unit);
        let zoom = h.state().ui.source.time_zoom;
        assert!(zoom.is_some_and(|[a, b]| b - a < 0.999), "{modifiers:?} {unit:?} did not zoom the waveform: {zoom:?}");
    }
}

#[test]
fn the_source_transport_bar_clears_in_and_out() {
    let mut h = harness(5);
    let marks = json!({"item":5,"in":Tick::from_seconds_f64(1.0).0,"out":Tick::from_seconds_f64(3.0).0});
    h.state_mut().session.execute("project.setMarks", marks).unwrap();
    settle(&mut h);
    let button = rect(&h, "source.transport.markers.clearInOut").center();
    click(&mut h, button);
    let view = filmcraft_engine::clip_ops::source_view(&h.state().session, filmcraft_project::ItemId(5)).unwrap();
    assert_eq!((view.mark_in, view.mark_out), (None, None), "{}", h.state().ui.status);
}

#[test]
fn a_clip_clicked_in_the_timeline_brings_effect_controls_out_from_behind_the_source_monitor() {
    for on in [true, false] {
        let mut h = harness(5);
        h.state_mut().session.prefs.timeline.show_effect_controls = on;
        let tab = rect(&h, "panel.tab.Source").center();
        click(&mut h, tab);
        assert!(h.state().ui.dock.is_visible(PanelKind::Source));
        assert!(!h.state().ui.dock.is_visible(PanelKind::EffectControls), "the two share a tab group");

        let sequence = h.state().session.active_sequence().unwrap();
        let clip = sequence.video_tracks[0].items[0].id.0;
        let at = rect(&h, &format!("timeline.clip.{clip}")).center();
        click(&mut h, at);
        assert_eq!(h.state().ui.dock.is_visible(PanelKind::EffectControls), on, "setting {on}");
        assert_eq!(h.state().ui.focused, PanelKind::Timeline, "the Timeline keeps the keys");
    }
}

/// The wrench menu's switch counts the Source monitor in audio samples: a press on the waveform then leaves the
/// playhead between frames.
#[test]
fn audio_time_units_are_switched_from_the_source_wrench_menu() {
    let mut h = harness(5);
    h.state_mut().ui.source.display = filmcraft_ui_egui::state::DisplayMode::AudioWaveform;
    settle(&mut h);
    let wrench = rect(&h, "source.settings").center();
    click(&mut h, wrench);
    let row = rect(&h, "source.settings.audioTimeUnits").center();
    click(&mut h, row);
    assert!(h.state().session.prefs.audio.time_units_in_source);

    let wave = rect(&h, "source.waveform");
    let rate = filmcraft_engine::clip_ops::source_view(&h.state().session, filmcraft_project::ItemId(5)).unwrap().rate;
    let off_frame = (1..20).any(|n| {
        click(&mut h, egui::pos2(wave.left() + wave.width() * 0.3 + n as f32, wave.center().y));
        let at = h.state().session.state.source_playhead;
        rate.snap(at) != at
    });
    assert!(off_frame, "every press landed on a frame");
}
