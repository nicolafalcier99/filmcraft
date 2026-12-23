//! The Charcoal theme on the Timeline: its drop marks take the theme's drop line, not the accent
//! fill, which is too dark there to see as a line, and its playhead keeps a colour of its own when
//! the focus outline is made brighter.

use crate::support::{Drive, builder, demo_session, driver, egui_rect, launch, rect_of, start, with_snapshots};
use filmcraft_project::BinEntry;
use serde_json::json;

driver!(Driver);

/// Every colour a shape strokes or fills with, and the area the shape covers.
fn painted(shape: &egui::Shape, out: &mut Vec<(egui::Color32, egui::Rect)>) {
    let area = shape.visual_bounding_rect();
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| painted(s, out)),
        egui::Shape::Rect(r) => out.extend([(r.fill, area), (r.stroke.color, area)]),
        egui::Shape::LineSegment { stroke, .. } => out.push((stroke.color, area)),
        egui::Shape::Path(p) => {
            out.push((p.fill, area));
            if let egui::epaint::ColorMode::Solid(color) = p.stroke.color {
                out.push((color, area));
            }
        }
        _ => {}
    }
}

/// The fill colours of the filled outlines (a path, or the mesh a polygon is drawn as) that lie inside `area`.
fn filled(shape: &egui::Shape, area: egui::Rect, out: &mut Vec<egui::Color32>) {
    let inside = area.contains_rect(shape.visual_bounding_rect());
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| filled(s, area, out)),
        egui::Shape::Path(p) if inside => out.push(p.fill),
        egui::Shape::Mesh(mesh) if inside && mesh.texture_id == egui::TextureId::default() => out.extend(mesh.vertices.iter().map(|v| v.color)),
        _ => {}
    }
}

#[test]
fn drop_marks_on_both_tracks_take_the_drop_line_and_the_playhead_keeps_its_own_colour() {
    let mut session = demo_session();
    session.execute("file.newSequence", json!({"name": "Charcoal drop", "width": 1280, "height": 720, "fps": 24.0})).expect("sequence");
    session.prefs.timeline.clip_mismatch_warning = false;
    let (harness, tx) = launch(session, with_snapshots(builder()));
    let mut d = start(Driver { harness, tx });
    d.ok("ui.set", json!({"theme": "charcoal"}));
    let p = &d.harness.state().session.project;
    let bin = p.root.children.iter().find_map(|e| match e {
        BinEntry::Bin(b) if b.name == "Footage" => Some(b.clone()),
        _ => None,
    });
    let bin = bin.expect("the demo has a Footage bin");
    let item = bin.children.iter().find_map(|e| match e {
        BinEntry::Item(i) if p.source_streams(*i) == (true, true) => Some(*i),
        _ => None,
    });
    let item = item.expect("a clip with picture and sound");
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    d.ok("engine.execute", json!({"command": "project.view.set", "params": {"view": "list"}}));
    d.ok("ui.menu.invoke", json!({"id": "projectPanel.openBin", "params": {"bin": bin.id.0, "how": "inPlace"}}));
    d.frames(4);
    let from = egui_rect(d.expect_rect(&format!("project.item.{}", item.0))).center();
    let row = egui_rect(d.expect_rect("timeline.track.V1.target"));
    let panel = egui_rect(d.expect_rect("panel.Timeline"));
    let to = egui::pos2(panel.min.x + d.harness.state().ui.timeline.header_w + 160.0, row.center().y);
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let send = |d: &mut Driver, event| {
        d.harness.input_mut().events.push(event);
        d.frames(1);
    };
    send(&mut d, egui::Event::PointerMoved(from));
    send(&mut d, button(from, true));
    for k in 1..=12 {
        send(&mut d, egui::Event::PointerMoved(from.lerp(to, k as f32 / 12.0)));
    }
    d.frames(2);
    crate::support::save_snapshot(&mut d, 0, "charcoal-drop.png");

    let color = craft::ui::runtime::env::Env::of_root(&d.harness.ctx).tokens.color;
    let ink = craft::ui::style::rgba_color;
    let mut shapes = Vec::new();
    d.harness.output().shapes.iter().for_each(|c| painted(&c.shape, &mut shapes));
    let mut wrong = Vec::new();
    // the linked sound's box is the Timeline's own drawing, the picture's the drop mark under the pointer
    for track in ["V1", "A1"] {
        let marks = d.elements(&format!("timeline.dropPreview.{track}"));
        let area = egui_rect(rect_of(marks.first().unwrap_or_else(|| panic!("a drop preview on {track}")))).expand(3.0);
        let inside: Vec<_> = shapes.iter().filter(|(_, r)| area.contains_rect(*r)).map(|(c, _)| *c).collect();
        if !inside.contains(&ink(color.line.drop)) || inside.contains(&ink(color.accent.solid)) {
            wrong.push(format!("{track}: the drop mark is not in line.drop alone"));
        }
    }
    // the playhead's line: the tall thin shapes over the tracks
    let panel = panel.expand(1.0);
    let lines: Vec<_> = shapes.iter().filter(|(_, r)| panel.contains_rect(*r) && r.width() < 6.0 && r.height() > 100.0).map(|(c, _)| *c).collect();
    if !lines.contains(&ink(color.line.playhead)) || lines.contains(&ink(color.line.focus)) {
        wrong.push("the playhead is not in line.playhead alone".to_string());
    }
    // its head on the ruler: the filled mark on the ruler, above the tracks
    // (the playhead stands at the sequence's start, where the head reaches past the ruler's start)
    let ruler = egui_rect(d.expect_rect("timeline.ruler")).expand2(egui::vec2(24.0, 1.0));
    let mut fills = Vec::new();
    d.harness.output().shapes.iter().for_each(|c| filled(&c.shape, ruler, &mut fills));
    if !fills.contains(&ink(color.line.playhead)) || fills.contains(&ink(color.line.focus)) {
        wrong.push(format!("the playhead's head is not in line.playhead alone: {fills:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    send(&mut d, button(to, false));
}
