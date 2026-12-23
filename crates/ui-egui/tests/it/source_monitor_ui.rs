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

/// A sound-only source counts in samples: its Out can be dragged to a few milliseconds, inside the first frame.
#[test]
fn the_source_out_can_be_dragged_into_the_first_frame_of_a_sound_only_clip() {
    let mut h = harness(11);
    h.state_mut().ui.source.time_zoom = Some([0.0, 0.01]);
    let item = filmcraft_project::ItemId(11);
    let rate = filmcraft_engine::clip_ops::source_view(&h.state().session, item).unwrap().rate;
    // the Out handle with the range ending at 100 ms, then at 200 ms: the points of 100 ms
    let mut handle = |end: f64| {
        let out = Tick::from_seconds_f64(end).0 - rate.frame_duration().0;
        h.state_mut().session.execute("project.setMarks", json!({"item":11,"out":out})).unwrap();
        settle(&mut h);
        rect(&h, "source.range.out").center()
    };
    let near = handle(0.1);
    let from = handle(0.2);
    let to = from - egui::vec2((from.x - near.x) * 1.9, 0.0);
    h.input_mut().events.push(egui::Event::PointerMoved(from));
    step(&mut h);
    h.input_mut().events.push(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
    step(&mut h);
    for k in 1..=8 {
        h.input_mut().events.push(egui::Event::PointerMoved(from.lerp(to, k as f32 / 8.0)));
        step(&mut h);
    }
    h.input_mut().events.push(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
    settle(&mut h);
    let end = filmcraft_engine::clip_ops::source_view(&h.state().session, item).unwrap().selected_range().end();
    assert!(end > Tick::ZERO && end < rate.frame_duration(), "the range ends where it was dropped, not on a frame: {end:?}");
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

/// The Source monitor on item 5, a file in a folder with a long name, in a window `width` wide.
fn long_named(width: f32) -> (Harness<'static, FilmcraftApp>, String) {
    const FOLDER: &str = "/Volumes/Cards/Day 2/Camera B";
    let name = "Interview at the harbour second take with wind noise 2026-12-20 A001_C014.mov".to_owned();
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.execute("source.open", json!({"item":5})).unwrap();
    let project = std::sync::Arc::make_mut(&mut s.project);
    let item = project.item_mut(filmcraft_project::ItemId(5)).unwrap();
    item.name.clone_from(&name);
    let filmcraft_project::ItemKind::Media(media) = &mut item.kind else { panic!("item 5 is media") };
    media.media = filmcraft_project::MediaRef::File { path: format!("{FOLDER}/A001_C014.mov") };
    let mut h = crate::support::with_shots(crate::support::harness().with_size(egui::vec2(width, 700.0))).build_eframe(move |cc| {
        filmcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
        FilmcraftApp::new(s, &egui::Context::default())
    });
    settle(&mut h);
    (h, format!("{name}\n{FOLDER}"))
}

fn painted_in(h: &Harness<'static, FilmcraftApp>, area: egui::Rect) -> Vec<String> {
    let texts = crate::support::painted_texts(h);
    texts.iter().filter(|t| area.contains(t.visual_bounding_rect().center())).map(|t| t.galley.text().to_owned()).collect()
}

/// The name of the opened clip stands over the picture, and changes with the clip.
#[test]
fn the_source_monitor_names_its_clip() {
    let mut h = harness(5);
    for item in [5, 6] {
        h.state_mut().session.execute("source.open", json!({"item":item})).unwrap();
        settle(&mut h);
        let name = h.state().session.project.item(filmcraft_project::ItemId(item)).unwrap().name.clone();
        let line = rect(&h, "source.name");
        assert!(rect(&h, "panel.Source").contains_rect(line));
        assert_eq!(painted_in(&h, line), [name]);
    }
}

/// In a narrow panel the name is cut in the middle, so its beginning and its end stay; the pointer on it tells the whole
/// name and the folder of the file.
#[test]
fn a_long_source_name_is_cut_in_the_middle_and_told_whole_on_hover() {
    use egui_kittest::kittest::{By, NodeT as _, Queryable as _};
    let (mut h, whole) = long_named(1000.0);
    let name = whole.lines().next().unwrap();
    let line = rect(&h, "source.name");
    assert!(rect(&h, "panel.Source").contains_rect(line));
    let painted = painted_in(&h, line);
    let [shown] = painted.as_slice() else { panic!("one line, not {painted:?}") };
    let (start, end) = shown.split_once('…').expect("the name is cut");
    assert!(name.starts_with(start.trim_end()) && name.ends_with(end.trim_start()) && start.len() > 5 && end.len() > 3, "{shown}");
    if let Some(dir) = crate::support::shots_dir() {
        std::fs::create_dir_all(&dir).unwrap();
        h.render().expect("wgpu render").save(dir.join("source-name-narrow.png")).unwrap();
    }
    h.input_mut().events.push(egui::Event::PointerMoved(line.center()));
    // the tooltip is a node of its own, with its text as the label; the line itself has no folder in its label
    let told = |h: &Harness<'static, FilmcraftApp>| {
        h.query_all(By::new()).any(|n| n.accesskit_node().label().is_some_and(|l| whole.lines().all(|part| l.contains(part))))
    };
    assert!(!told(&h));
    for _ in 0..200 {
        if told(&h) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        step(&mut h);
    }
    assert!(told(&h), "the whole name and the folder: {:?}", h.query_all(By::new()).filter_map(|n| n.accesskit_node().label()).collect::<Vec<_>>());
}

/// The volume's dial and number are one value: the wheel over the dial moves the number's, a typed number the dial's, and
/// a click of the mouse wheel on either sets 0 dB. Opening another clip leaves it as it is.
#[test]
fn the_source_volume_dial_and_number_are_one_value_and_a_wheel_click_sets_it_back() {
    let mut h = harness(5);
    let volume = |h: &Harness<'static, FilmcraftApp>| h.state().session.prefs.audio.source_volume;
    let middle = |h: &mut Harness<'static, FilmcraftApp>, at: egui::Pos2| {
        h.input_mut().events.push(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Middle, pressed, modifiers: egui::Modifiers::NONE });
            step(h);
        }
        settle(h);
    };
    let (dial, number) = (rect(&h, "source.volume").center(), rect(&h, "source.volume.value").center());
    let down = dial + egui::vec2(0.0, 12.0);
    let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    for event in [egui::Event::PointerMoved(dial), press(dial, true), egui::Event::PointerMoved(dial + egui::vec2(0.0, 6.0)), egui::Event::PointerMoved(down)] {
        h.input_mut().events.push(event);
        step(&mut h);
    }
    let turning = volume(&h);
    h.input_mut().events.push(press(down, false));
    settle(&mut h);
    let turned = volume(&h);
    assert!(turned < -1.0 && turning == 0.0, "a drag down turns it down, kept at its end: {turning}, {turned}");
    middle(&mut h, dial);
    assert_eq!(volume(&h), 0.0, "a wheel click on the dial");

    click(&mut h, number);
    h.input_mut().events.push(egui::Event::Text("-18".into()));
    step(&mut h);
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(volume(&h), -18.0, "typed");
    h.state_mut().session.execute("source.open", json!({"item": 6})).unwrap();
    settle(&mut h);
    assert_eq!(volume(&h), -18.0, "another clip plays at the same volume");
    middle(&mut h, number);
    assert_eq!(volume(&h), 0.0, "a wheel click on the number");
}
