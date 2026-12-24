//! View menu and monitor behavior, driven through the control channel.

use crate::support::{Drive, builder, demo_session, driver, first_media_item, launch, painted_rects, shots_dir, start, with_shots};
use filmcraft_ui_egui::control::ControlRequest;
use serde_json::{Value, json};

driver! { Driver {} }

impl Driver {
    fn demo() -> Self {
        let (harness, tx) = launch(demo_session(), with_shots(builder()));
        start(Driver { harness, tx })
    }
    fn menu(&mut self, id: &str) -> Value {
        self.menu_settle(id, 2)
    }
    fn program(&mut self) -> Value {
        self.ok("ui.inspect", json!({}))["ui"]["program"].clone()
    }
    fn rect(&mut self, id: &str) -> [f64; 4] {
        self.try_rect(id).unwrap_or_else(|| panic!("no element {id}"))
    }
    fn try_rect(&mut self, id: &str) -> Option<[f64; 4]> {
        let v = self.ok("ui.elements", json!({"prefix": id}));
        let e = v.as_array().unwrap().iter().find(|e| e["id"] == id)?.clone();
        let r: Vec<f64> = e["rect"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        Some([r[0], r[1], r[2], r[3]])
    }
    fn shot(&mut self, name: &str) {
        let Some(dir) = shots_dir() else { return };
        // Give frame workers time to deliver full-resolution frames.
        for _ in 0..8 {
            self.frames(3);
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        let img = self.harness.render().expect("wgpu render");
        std::fs::create_dir_all(&dir).unwrap();
        img.save(dir.join(format!("view-{name}.png"))).unwrap();
    }
}

#[test]
fn view_menu_resolutions_and_display_modes() {
    let mut d = Driver::demo();
    d.exec("playhead.set", json!({"seconds": 2}));
    d.menu("view.display.comparison");
    let p = d.program();
    assert_eq!(p["display"], "Comparison");
    let r0 = p["compare_ref"].as_i64().unwrap();
    d.exec("playhead.set", json!({"seconds": 4}));
    assert_eq!(d.program()["compare_ref"].as_i64(), Some(r0));
    d.frames(3);
    assert!(d.try_rect("program.compare.reference").is_some());
    d.click("program.compare.next");
    let r1 = d.program()["compare_ref"].as_i64().unwrap();
    assert!(r1 > r0, "reference stepped forward: {r0} → {r1}");
    d.menu("view.display.multicam");
    assert_eq!(d.program()["multicam"], true);
    d.menu("view.display.composite");
    let p = d.program();
    assert_eq!((p["multicam"].as_bool(), p["display"].as_str()), (Some(false), Some("Composite")));

    d.ok("ui.menu.invoke", json!({"id": "view.addGuide", "params": {"orientation": "vertical", "position": 1300}}));
    let guides = d.program()["guides"].clone();
    assert_eq!(guides.as_array().unwrap().len(), 1);
    d.ok("ui.menu.invoke", json!({"id": "view.guideTemplates.save", "params": {"name": "One line"}}));
    let prefs = d.exec("prefs.get", json!({"key": "guides.templates"}));
    assert_eq!(prefs[0]["name"], "One line");
    assert_eq!(prefs[0]["guides"].as_array().unwrap().len(), 1);
    d.menu("view.clearGuides");
    assert!(d.program()["guides"].as_array().unwrap().is_empty());
    d.ok("ui.menu.invoke", json!({"id": "view.guideTemplates.apply", "params": {"monitor": "program", "name": "One line"}}));
    assert_eq!(d.program()["guides"], guides);
    d.ok("ui.menu.invoke", json!({"id": "view.guideTemplates.delete", "params": {"name": "One line"}}));
    assert!(d.exec("prefs.get", json!({"key": "guides.templates"})).as_array().unwrap().is_empty());
}

#[test]
fn alpha_display_mode_shows_a_live_render() {
    use filmcraft_ui_egui::frames::Target;
    let shown_live = |d: &mut Driver, live: bool| {
        let is = |d: &Driver| match d.harness.state().program_picture().map(|k| k.target) {
            Some(Target::SequenceLive(_)) => live,
            Some(Target::Sequence(_)) => !live,
            _ => false,
        };
        for _ in 0..600 {
            if is(d) {
                break;
            }
            d.frames(1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(is(d), "live render {live}: {:?}", d.harness.state().program_picture());
    };
    let mut d = Driver::demo();
    d.menu("view.display.alpha");
    shown_live(&mut d, true);
    d.menu("view.display.red");
    shown_live(&mut d, false);
    // a channel display mode has no grid (monitor.rs: `grid = transparency_grid && !channel`), so the grid branch runs in Composite
    d.menu("view.display.composite");
    d.ok("ui.menu.invoke", json!({"id": "view.transparencyGrid", "params": {"monitor": "program"}}));
    shown_live(&mut d, true);
    d.ok("ui.menu.invoke", json!({"id": "view.transparencyGrid", "params": {"monitor": "program"}}));
    shown_live(&mut d, false);
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

#[test]
fn the_source_waveform_shades_the_span_the_ruler_marks() {
    let mut d = Driver::demo();
    let sound = d.app().session.project.items.values().find(|i| i.has_audio() && !i.has_video()).map(|i| i.id).expect("a sound clip in the demo");
    d.exec("source.open", json!({"item": sound.0}));
    let rate = filmcraft_engine::clip_ops::source_view(&d.app().session, sound).unwrap().rate;
    let (mark_in, mark_out) = (12, 23);
    d.exec("project.setMarks", json!({"item": sound.0, "in": rate.tick_of(mark_in).0, "out": rate.tick_of(mark_out).0}));
    // zoomed in to the start of the clip, so a frame spans several points
    d.ok("ui.set", json!({"source": {"time_zoom": [0.0, 0.05]}}));
    d.frames(4);
    // the strips are as wide as their rows but show the same times, so an edge is compared as its share of its strip
    let share = |area: [f64; 4], x: f32| (f64::from(x) - area[0]) / area[2];
    let filled: Vec<egui::Rect> =
        painted_rects(&d.harness).into_iter().filter(|(r, clip)| r.fill.a() > 0 && clip.contains_rect(r.rect)).map(|(r, _)| r.rect).collect();
    // strictly inside a strip's width (not its background) and within its height
    let inside = |area: [f64; 4]| {
        filled.iter().filter(move |r| {
            share(area, r.left()) > 0.001
                && share(area, r.right()) < 0.999
                && f64::from(r.top()) >= area[1] - 0.5
                && f64::from(r.bottom()) <= area[1] + area[3] + 0.5
        })
    };
    let widest = |a: &&egui::Rect, b: &&egui::Rect| a.width().total_cmp(&b.width());
    let (wave, ruler) = (d.rect("source.waveform"), d.rect("source.scrubBar"));
    let band = inside(ruler).max_by(widest).expect("the ruler shades the marked span");
    let frame = (share(ruler, band.right()) - share(ruler, band.left())) / (mark_out - mark_in + 1) as f64;
    assert!(frame * ruler[2] > 2.0, "zoomed in, a frame is wider than the rounding: {frame}");
    let shade = inside(wave)
        .filter(|r| (share(wave, r.left()) - share(ruler, band.left())).abs() < frame / 4.0)
        .max_by(widest)
        .expect("the waveform shades the marked span from the In mark, as the ruler does");
    assert!(
        (share(wave, shade.right()) - share(ruler, band.right())).abs() < frame / 4.0,
        "the waveform's shade ends where the ruler's band does, past the Out frame: {shade:?} in {wave:?}, {band:?} in {ruler:?}"
    );
}

/// The monitors' zoom bar stands clear of the ruler's ticks over it, by more than half its own height.
#[test]
fn the_monitors_zoom_bar_stands_clear_of_the_ruler() {
    let mut d = Driver::demo();
    let item = d.app().session.project.items.values().find(|i| i.name == "Ocean_Sunset.mp4").map(|i| i.id.0).expect("a video clip in the demo");
    for monitor in ["program", "source"] {
        if monitor == "source" {
            d.exec("source.open", json!({"item": item}));
            d.frames(3);
        }
        d.shot(&format!("bar-{monitor}"));
        let (ruler, bar) = (d.rect(&format!("{monitor}.scrubBar")), d.rect(&format!("{monitor}.zoomBar.track")));
        let gap = bar[1] - (ruler[1] + ruler[3]);
        assert!(gap > bar[3] / 2.0, "{monitor}: {gap} points between the ruler and its zoom bar");
    }
}

#[test]
fn time_zoom_bar_zooms_and_scrolls_the_monitor_ruler() {
    let mut d = Driver::demo();
    let seq = d.exec("sequence.inspect", json!({}));
    let duration = num(&seq["duration"]);
    let track = d.rect("program.zoomBar.track");
    let bar = d.rect("program.scrubBar");
    let y = track[1] + track[3] / 2.0;
    // the bar's span holds room past the sequence's end, so the thumb is shorter than the track: its right end is
    // the zoom handle
    let thumb0 = d.rect("program.zoomBar");
    let end = thumb0[0] + thumb0[2] - 2.0;
    d.ok("ui.drag", json!({"from": {"x": end, "y": y}, "to": {"x": end - thumb0[2] / 2.0, "y": y}, "steps": 8}));
    // the zoom eases: let it settle before reading the thumb
    d.frames(60);
    let z = d.program()["time_zoom"].clone();
    assert!(num(&z[0]) == 0.0 && num(&z[1]) < 0.9 && num(&z[1]) > 0.1, "zoomed in from the start: {z}");
    let thumb = d.rect("program.zoomBar");
    assert!(thumb[2] < thumb0[2], "the thumb shrank with the zoom");
    let (x, shift) = (thumb[0] + thumb[2] / 2.0, track[2] * 0.1);
    d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + shift, "y": y}, "steps": 8}));
    d.frames(60);
    let z2 = d.program()["time_zoom"].clone();
    assert!(num(&z2[0]) > num(&z[0]) && (num(&z2[1]) - num(&z2[0]) - num(&z[1])).abs() < 1e-9, "scrolled, same range: {z2}");
    let source = d.ok("ui.inspect", json!({}))["ui"]["source"]["time_zoom"].clone();
    assert!(source.is_null(), "the Source monitor keeps its own range: {source}");
    d.ok("ui.click", json!({"x": bar[0] + bar[2] / 2.0, "y": bar[1] + bar[3] / 2.0}));
    d.frames(2);
    let playhead = num(&d.exec("sequence.inspect", json!({}))["playhead"]);
    let want = duration * (num(&z2[0]) + num(&z2[1])) / 2.0;
    assert!((playhead - want).abs() < duration * 0.01, "playhead {playhead} for {want}");
    d.ok("ui.set", json!({"program": {"time_zoom": [0.9, 0.1]}}));
    d.frames(2);
    d.ok("ui.click", json!({"x": bar[0] + bar[2] / 2.0, "y": bar[1] + bar[3] / 2.0}));
    d.frames(2);
    let playhead = num(&d.exec("sequence.inspect", json!({}))["playhead"]);
    assert!((playhead - duration / 2.0).abs() < duration * 0.01, "playhead {playhead} for full range");
}

#[test]
fn snap_in_program_monitor_and_graphics_menu() {
    let mut d = Driver::demo();
    d.exec("playhead.set", json!({"seconds": 2}));
    let r = d.exec("graphics.newRectangle", json!({"position": [880, 300], "size": [200, 100]}));
    let clip = r["clip"].as_u64().unwrap();
    d.frames(4);
    let drag_by = |d: &mut Driver, frame_dx: f64, extra: f64| {
        let pic = d.rect("program.picture");
        let k = pic[2] / 1920.0;
        let lr = d.rect(&format!("program.layer.{clip}.0"));
        // inside the box, clear of its edge handles and off the centre: there the anchor point is picked, and dragging
        // it moves the anchor point instead of the layer
        let (x, y) = (lr[0] + lr[2] * 0.3, lr[1] + lr[3] / 2.0);
        d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + frame_dx * k + extra, "y": y}, "steps": 8}));
        d.frames(2);
    };
    let pos_x = |d: &mut Driver| d.exec("graphics.list", json!({"clip": clip}))["layers"][0]["position"][0].as_f64().unwrap();
    drag_by(&mut d, 80.0, 3.0);
    assert!((pos_x(&mut d) - 960.0).abs() < 0.01, "snapped to the centre: {}", pos_x(&mut d));
    d.ok("ui.menu.invoke", json!({"id": "view.addGuide", "params": {"orientation": "vertical", "position": 1300}}));
    drag_by(&mut d, 240.0, -4.0);
    assert!((pos_x(&mut d) - 1200.0).abs() < 0.01, "right edge on the guide: {}", pos_x(&mut d));
    d.shot("snap");
    d.menu("view.snapInProgramMonitor");
    assert_eq!(d.program()["snap"], false);
    drag_by(&mut d, -240.0, 4.0);
    assert!((pos_x(&mut d) - 960.0).abs() > 1.0, "free move: {}", pos_x(&mut d));
}

#[test]
fn snap_in_program_monitor_snaps_video_clip_motion_drags() {
    let mut d = Driver::demo();
    let seq = d.exec("sequence.inspect", json!({}));
    let c = &seq["video"][0]["items"][0];
    let (clip, start, dur) = (c["clip"].as_u64().unwrap(), c["start"].as_i64().unwrap(), c["duration"].as_i64().unwrap());
    d.exec("playhead.set", json!({"time": start + dur / 2}));
    d.exec("timeline.select", json!({"clips": [clip]}));
    // half size, centred 80 frame pixels left of the frame centre
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "scale", "value": 50.0}));
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "position", "value": [880.0, 540.0]}));
    d.frames(3);
    d.exec("effects.select", json!({"clip": clip, "effect": "motion"}));
    d.frames(3);
    let pos_x = |d: &mut Driver| {
        let app = d.harness.state();
        let it = app.session.active_sequence().unwrap().find_item(filmcraft_project::ClipId(clip)).unwrap().1;
        let mt = it.source_time_at(app.session.playhead());
        it.effect("motion").unwrap().param("position").unwrap().vec2_at(mt).x
    };
    let drag = |d: &mut Driver, frame_dx: f64, extra: f64| {
        let pic = d.rect("program.picture");
        let k = pic[2] / 1920.0;
        let b = d.rect("program.transform");
        // off the anchor point at the centre
        let (x, y) = (b[0] + b[2] * 0.3, b[1] + b[3] * 0.3);
        d.ok("ui.drag", json!({"from": {"x": x, "y": y}, "to": {"x": x + frame_dx * k + extra, "y": y}, "steps": 8}));
        d.frames(2);
    };
    // the box centre goes 80 frame pixels + 3 screen pixels towards the frame centre: it snaps onto it
    drag(&mut d, 80.0, 3.0);
    assert!((pos_x(&mut d) - 960.0).abs() < 0.01, "snapped to the frame centre: {}", pos_x(&mut d));
    // snapping off: the same kind of drag lands off the centre
    d.menu("view.snapInProgramMonitor");
    assert_eq!(d.program()["snap"], false);
    // back to the start, then the same drag towards the centre: it moves as far as the pointer did
    d.exec("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "position", "value": [880.0, 540.0]}));
    d.frames(3);
    let k = d.rect("program.picture")[2] / 1920.0;
    drag(&mut d, 80.0, 3.0);
    let free = pos_x(&mut d);
    assert!((free - (960.0 + 3.0 / k)).abs() < 1.5 && (free - 960.0).abs() > 0.5, "free move near the centre: {free}");
}

#[test]
fn elements_wait_for_the_timeline_zoom_to_settle() {
    let mut d = Driver::demo();
    let project = d.exec("project.inspect", json!({}));
    let item = first_media_item(&project).expect("a movie in the demo project");
    // opening a sequence fits the timeline with an animated zoom: rects read right away must
    // already be the final ones
    d.exec("file.newSequence", json!({"name": "Zoom", "fromItem": item}));
    let clip = d.exec("sequence.inspect", json!({}))["video"][0]["items"][0]["clip"].as_u64().expect("clip");
    let id = format!("timeline.clip.{clip}");
    let first = d.rect(&id);
    d.frames(120);
    let settled = d.rect(&id);
    for k in 0..4 {
        assert!((first[k] - settled[k]).abs() < 0.5, "rect read while zooming {first:?}, settled {settled:?}");
    }
}

/// Frames until `ui.elements` answers (it retries while the timeline is still zooming).
fn elements_latency(d: &mut Driver) -> usize {
    let (req, reply) = ControlRequest::new("ui.elements", json!({"prefix": "timeline."}));
    d.tx.send(req).unwrap();
    for n in 1..=600 {
        d.frames(1);
        if let Ok(v) = reply.try_recv() {
            assert_eq!(v["ok"], true, "{v}");
            return n;
        }
    }
    panic!("ui.elements never answered");
}

#[test]
fn elements_answer_promptly_once_the_timeline_is_at_rest() {
    let mut d = Driver::demo();
    d.frames(120);
    // a timeline at rest must not keep `ui.elements` waiting (the animation snaps to its target)
    assert!(elements_latency(&mut d) <= 3);
    for pps in [40.0, 400.0, 7.5] {
        d.ok("ui.set", json!({"timeline": {"pps": pps}}));
        d.ok("ui.set", json!({"timeline": {"scroll": 1.5}}));
        d.frames(120);
        let n = elements_latency(&mut d);
        assert!(n <= 3, "ui.elements took {n} frames at rest after zooming to {pps} px/s");
    }
}

/// In a window where the monitors' height limits the picture, the picture stands clear of the timecode row under it, by
/// more than a quarter of the row's height.
#[test]
fn the_monitors_picture_stands_clear_of_the_timecode_row() {
    let mut d = Driver::demo();
    d.harness.set_size(egui::vec2(1440.0, 870.0));
    let item = d.app().session.project.items.values().find(|i| i.name == "Ocean_Sunset.mp4").map(|i| i.id.0).expect("a video clip in the demo");
    for (monitor, panel) in [("program", "panel.Program"), ("source", "panel.Source")] {
        if monitor == "source" {
            d.exec("source.open", json!({"item": item}));
        }
        d.frames(4);
        let (picture, panel) = (d.rect(&format!("{monitor}.picture")), d.rect(panel));
        assert!(picture[2] < panel[2], "{monitor}: the height limits the picture");
        let row = d.rect(&format!("{monitor}.timecode"));
        let gap = row[1] - (picture[1] + picture[3]);
        assert!(gap > row[3] / 4.0, "{monitor}: {gap} points between the picture and the timecode row");
    }
}

/// Manage Guides acts on the template a row names even after another command changed the list under the open dialog:
/// with A deleted meanwhile, Delete on B's row deletes B, not C.
#[test]
fn manage_guides_rows_keep_their_templates() {
    let mut d = Driver::demo();
    d.ok("ui.menu.invoke", json!({"id": "view.addGuide", "params": {"orientation": "vertical", "position": 1300}}));
    for name in ["A", "B", "C"] {
        d.ok("ui.menu.invoke", json!({"id": "view.guideTemplates.save", "params": {"name": name}}));
    }
    d.ok("ui.menu.invoke", json!({"id": "view.guideTemplates.manage", "params": {"monitor": "program"}}));
    d.frames(3);
    d.ok("ui.menu.invoke", json!({"id": "view.guideTemplates.delete", "params": {"name": "A"}}));
    d.frames(2);
    // the open dialog still lists A, B, C: B is its second row
    d.click("guides.manage.row.1");
    d.click("guides.manage.delete");
    d.frames(3);
    let names: Vec<Value> = d.exec("prefs.get", json!({"key": "guides.templates"})).as_array().unwrap().iter().map(|t| t["name"].clone()).collect();
    assert_eq!(names, [json!("C")], "B went, C stayed");
}

/// Zoom stands at the start beside the current time and Playback Resolution at the end beside the duration (Nick,
/// 2026-12-16), apart, on the times' line; a monitor too narrow for one line puts them together on a line of their own
/// under the times.
#[test]
fn zoom_stands_by_the_time_and_resolution_by_the_duration() {
    let mut d = Driver::demo();
    let item = d.app().session.project.items.values().find(|i| i.name == "Ocean_Sunset.mp4").map(|i| i.id.0).expect("a video clip in the demo");
    d.exec("source.open", json!({"item": item}));
    let centre_y = |r: [f64; 4]| r[1] + r[3] / 2.0;
    d.harness.set_size(egui::vec2(2600.0, 1200.0));
    d.frames(6);
    for (monitor, panel) in [("program", "panel.Program"), ("source", "panel.Source")] {
        let (panel, time) = (d.rect(panel), d.rect(&format!("{monitor}.timecode")));
        let (zoom, res) = (d.rect(&format!("{monitor}.zoom")), d.rect(&format!("{monitor}.resolution")));
        let after_time = zoom[0] - (time[0] + time[2]);
        let between = res[0] - (zoom[0] + zoom[2]);
        let to_end = panel[0] + panel[2] - (res[0] + res[2]);
        assert!(after_time >= 0.0 && after_time < between, "{monitor}: Zoom stands by the time ({after_time} from it, {between} from Resolution)");
        assert!(to_end < between, "{monitor}: Resolution stands toward the end ({to_end} from it, {between} from Zoom)");
        assert!((centre_y(zoom) - centre_y(time)).abs() < time[3] / 2.0, "{monitor}: Zoom on the times' line");
        assert!((centre_y(res) - centre_y(time)).abs() < time[3] / 2.0, "{monitor}: Resolution on the times' line");
    }
    d.shot("controls-wide");
    d.harness.set_size(egui::vec2(900.0, 800.0));
    d.frames(6);
    d.shot("controls-narrow");
    let (time, zoom, res) = (d.rect("program.timecode"), d.rect("program.zoom"), d.rect("program.resolution"));
    assert!(zoom[1] >= time[1] + time[3] - 1.0 && res[1] >= time[1] + time[3] - 1.0, "narrow: under the times");
    assert!((centre_y(zoom) - centre_y(res)).abs() < zoom[3] / 2.0 && res[0] > zoom[0], "narrow: together on one line, Zoom first");
}

/// A click of the mouse wheel on a monitor's Zoom select sets the zoom to Fit (Nick, 2026-12-21), on both monitors;
/// the ordinary click still opens the list and leaves the zoom as it is.
#[test]
fn a_wheel_click_on_the_zoom_select_sets_fit() {
    let mut d = Driver::demo();
    let item = d.app().session.project.items.values().find(|i| i.name == "Ocean_Sunset.mp4").map(|i| i.id.0).expect("a video clip in the demo");
    d.exec("source.open", json!({"item": item}));
    d.frames(4);
    for monitor in ["program", "source"] {
        let fit = d.rect(&format!("{monitor}.picture"));
        d.ok("ui.menu.invoke", json!({"id": "view.magnification.200", "params": {"monitor": monitor}}));
        d.frames(3);
        let zoomed = d.rect(&format!("{monitor}.picture"));
        assert!(zoomed != fit, "{monitor}: the premise: 200 % changes the picture: {fit:?} → {zoomed:?}");

        d.ok("ui.click", json!({"id": format!("{monitor}.zoom"), "button": "middle"}));
        d.frames(4);
        let after = d.rect(&format!("{monitor}.picture"));
        for k in 0..4 {
            assert!((after[k] - fit[k]).abs() < 1.0, "{monitor}: the wheel click set Fit: {fit:?} → {after:?}");
        }

        d.ok("ui.menu.invoke", json!({"id": "view.magnification.200", "params": {"monitor": monitor}}));
        d.frames(3);
        d.ok("ui.click", json!({"id": format!("{monitor}.zoom")}));
        d.frames(3);
        let kept = d.rect(&format!("{monitor}.picture"));
        assert!(kept != fit, "{monitor}: an ordinary click leaves the zoom: {kept:?}");
        d.ok("ui.key", json!({"key": "Escape"}));
        d.frames(3);
    }
}

/// Holding the mouse wheel down and dragging moves the picture in both monitors with the pointer, from Fit too and
/// whatever tool is picked, and the picture stays where it was let go. Fit brings it back.
#[test]
fn a_held_mouse_wheel_moves_the_monitors_picture() {
    use filmcraft_ui_egui::state::Tool;
    let mut d = Driver::demo();
    let item = d.app().session.project.items.values().find(|i| i.name == "Ocean_Sunset.mp4").map(|i| i.id.0).expect("a video clip in the demo");
    d.exec("source.open", json!({"item": item}));
    let mut wrong = Vec::new();
    for monitor in ["program", "source"] {
        let pan = |d: &mut Driver| if monitor == "program" { d.app().ui.program.pan } else { d.app().ui.source.pan };
        for zoom in ["fit", "200"] {
            for tool in [Tool::Selection, Tool::Razor, Tool::Hand, Tool::Pen, Tool::Type] {
                d.app().ui.tool = tool;
                d.ok("ui.menu.invoke", json!({"id": "view.magnification.fit", "params": {"monitor": monitor}}));
                d.ok("ui.menu.invoke", json!({"id": format!("view.magnification.{zoom}"), "params": {"monitor": monitor}}));
                d.frames(4);
                let picture = d.rect(&format!("{monitor}.picture"));
                let at = egui::pos2((picture[0] + picture[2] / 2.0) as f32, (picture[1] + picture[3] / 2.0) as f32);
                let before = pan(&mut d);
                let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Middle, pressed, modifiers: egui::Modifiers::NONE };
                let mut events = vec![egui::Event::PointerMoved(at), button(at, true)];
                events.extend((1..=6).map(|n| egui::Event::PointerMoved(at + egui::vec2(5.0, 3.0) * n as f32)));
                events.push(button(at + egui::vec2(30.0, 18.0), false));
                for event in events {
                    d.harness.input_mut().events.push(event);
                    d.harness.step();
                }
                d.frames(4);
                let after = pan(&mut d);
                let moved = [after[0] - before[0], after[1] - before[1]];
                if (moved[0] - 30.0).abs() > 1.5 || (moved[1] - 18.0).abs() > 1.5 {
                    wrong.push(format!("{monitor} at {zoom} with {tool:?}: moved {moved:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "the picture follows the pointer by 30, 18:\n{}", wrong.join("\n"));
}

/// The held wheel moves the Program picture whatever lies over it: the handles of a selected clip's Motion or Corner Pin
/// (their middle and a corner), a selected title or a guide, while playing, and with the small turn a press gives the
/// wheel. Nothing in the project changes.
#[test]
fn a_held_mouse_wheel_moves_the_picture_under_what_lies_over_it() {
    let mut wrong = Vec::new();
    for case in ["nothing selected", "clip selected", "motion", "corner_pin", "title", "guide", "playing", "wheel turned"] {
        for place in [(0.5, 0.5), (0.003, 0.003), (0.3, 0.7)] {
            let mut d = Driver::demo();
            let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].clone();
            d.exec("playhead.set", json!({"time": clip.start.0 + clip.duration.0 / 2}));
            d.exec("timeline.select", json!({"clips": if case == "nothing selected" { vec![] } else { vec![clip.id.0] }}));
            match case {
                "motion" => drop(d.exec("effects.select", json!({"clip": clip.id.0, "effect": "motion"}))),
                "corner_pin" => {
                    d.exec("effects.apply", json!({"clips": [clip.id.0], "effect": "corner_pin"}));
                    d.exec("effects.select", json!({"clip": clip.id.0, "effect": "corner_pin"}));
                }
                "title" => drop(d.exec("graphics.newText", json!({"text": "A title across the picture"}))),
                "guide" => {
                    let position = 1920.0 * place.0;
                    d.ok("ui.menu.invoke", json!({"id": "view.addGuide", "params": {"orientation": "vertical", "position": position}}));
                }
                "playing" => drop(d.exec("playback.forward", json!({}))),
                _ => {}
            }
            d.frames(4);
            let picture = d.rect("program.picture");
            let at = egui::pos2((picture[0] + picture[2] * place.0) as f32, (picture[1] + picture[3] * place.1) as f32);
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Middle, pressed, modifiers: egui::Modifiers::NONE };
            let project = serde_json::to_value(&d.app().session.project).unwrap();
            let guides = d.app().ui.program.guides.iter().map(|guide| guide.position).collect::<Vec<_>>();
            let mut events = vec![egui::Event::PointerMoved(at), button(at, true)];
            if case == "wheel turned" {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, 2.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            events.extend((1..=6).map(|n| egui::Event::PointerMoved(at + egui::vec2(5.0, 3.0) * n as f32)));
            events.push(button(at + egui::vec2(30.0, 18.0), false));
            for event in events {
                d.harness.input_mut().events.push(event);
                d.harness.step();
            }
            d.frames(4);
            let moved = d.app().ui.program.pan;
            if (moved[0] - 30.0).abs() > 3.0 || (moved[1] - 18.0).abs() > 3.0 {
                wrong.push(format!("{case} at {place:?}: moved {moved:?}, zoom {:?}", d.app().ui.program.zoom));
            }
            assert!(serde_json::to_value(&d.app().session.project).unwrap() == project, "{case} at {place:?} changed the project");
            assert_eq!(d.app().ui.program.guides.iter().map(|guide| guide.position).collect::<Vec<_>>(), guides, "{case} at {place:?}");
        }
    }
    assert!(wrong.is_empty(), "the picture follows the pointer by 30, 18:\n{}", wrong.join("\n"));
}
