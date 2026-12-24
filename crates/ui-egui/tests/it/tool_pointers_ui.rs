//! The drawn pointers of the tools: what the Timeline and both monitors show, with the demo project.

use craft::behavior::{Cursor, PaintedCursor};
use craft::ui::primitives::painted_image;
use craft::ui::runtime::cursor::current;
use craft::ui::runtime::env::Env;
use egui::{Modifiers, Pos2, pos2};
use serde_json::json;

use crate::support::{Drive, Launch, builder, demo_session, driver};

driver!(Driver);

impl Driver {
    fn demo() -> Self {
        let mut d = Driver::open(demo_session(), builder());
        d.frames(3);
        d
    }

    fn push(&mut self, event: egui::Event) {
        self.harness.input_mut().events.push(event);
    }

    fn hold(&mut self, mods: Modifiers) {
        self.push(egui::Event::ModifiersChanged(mods));
        self.frames(3);
    }

    fn pointer_at(&mut self, at: Pos2) -> Option<Cursor> {
        self.push(egui::Event::PointerMoved(at));
        self.frames(3);
        current(&self.harness.ctx)
    }

    fn middle_of(&mut self, id: &str) -> Pos2 {
        let [x, y, w, h] = self.expect_rect(id).map(|v| v as f32);
        pos2(x + w / 2.0, y + h / 2.0)
    }

    /// The first V1 clip's body, clear of its edges and its value line.
    fn clip_point(&mut self) -> Pos2 {
        let seq = self.exec("sequence.inspect", json!({}));
        let clip = seq["video"][0]["items"][0]["clip"].as_u64().unwrap();
        let [x, y, w, h] = self.expect_rect(&format!("timeline.clip.{clip}")).map(|v| v as f32);
        pos2(x + w / 2.0, y + h * 0.6)
    }
}

fn icon(cursor: &Option<Cursor>) -> Option<&str> {
    match cursor {
        Some(Cursor::Painted(PaintedCursor::Tool { icon, .. })) => Some(icon.name()),
        _ => None,
    }
}

#[test]
fn the_timeline_tools_show_pointers_of_their_own() {
    let mut d = Driver::demo();
    let at = d.clip_point();
    for (tool, name) in [
        ("Slip", "pointer_slip"),
        ("Slide", "pointer_slide"),
        ("Ripple", "pointer_ripple"),
        ("Rolling", "pointer_rolling"),
        ("RateStretch", "pointer_rate_stretch"),
        ("Remix", "pointer_remix"),
        ("TrackSelectForward", "pointer_track_select"),
        ("TrackSelectBackward", "pointer_track_select_back"),
    ] {
        d.ok("ui.set", json!({"tool": tool}));
        d.frames(3);
        assert_eq!(icon(&d.pointer_at(at)), Some(name), "{tool}");
    }
}

/// The Hand is one hand wherever it works: the Timeline and both monitors.
#[test]
fn the_hand_is_the_same_on_every_panel_that_has_it() {
    let mut d = Driver::demo();
    let item = d.app().session.project.items.values().find(|i| i.name == "Ocean_Sunset.mp4").map(|i| i.id.0).expect("a video clip in the demo");
    d.exec("source.open", json!({"item": item}));
    d.ok("ui.set", json!({"tool": "Hand"}));
    d.frames(4);
    let places = [d.clip_point(), d.middle_of("program.picture"), d.middle_of("source.picture")];
    for at in places {
        assert_eq!(d.pointer_at(at), Some(Cursor::Painted(PaintedCursor::Hand)), "at {at:?}");
    }
}

/// The Zoom tool's minus follows the key the preference names, with the mouse still.
#[test]
fn the_zoom_pointer_shows_the_minus_while_its_key_is_held() {
    let mut d = Driver::demo();
    d.ok("ui.set", json!({"tool": "Zoom"}));
    d.frames(3);
    let at = d.clip_point();
    let zoom = |out| Some(Cursor::Painted(PaintedCursor::zoom(out)));
    assert_eq!(d.pointer_at(at), zoom(false));
    d.hold(Modifiers::ALT);
    assert_eq!(current(&d.harness.ctx), zoom(true), "Option, the preset key");
    d.hold(Modifiers::NONE);
    assert_eq!(current(&d.harness.ctx), zoom(false));
    d.exec("prefs.set", json!({"key": "mouse.zoomOut.shift", "value": true}));
    d.exec("prefs.set", json!({"key": "mouse.zoomOut.alt", "value": false}));
    d.frames(3);
    d.hold(Modifiers::ALT);
    assert_eq!(current(&d.harness.ctx), zoom(false), "Option is no longer the key");
    d.hold(Modifiers::SHIFT);
    assert_eq!(current(&d.harness.ctx), zoom(true));
}

#[test]
fn the_move_pointer_over_a_graphic_is_drawn_in_the_same_family() {
    let mut d = Driver::demo();
    d.exec("graphics.newText", json!({"text": "Title", "position": [960, 540], "size": 200}));
    d.frames(6);
    // over the text, off the anchor point in its middle
    let at = d.middle_of("program.picture") + egui::vec2(40.0, -14.0);
    assert_eq!(d.pointer_at(at), Some(Cursor::Painted(PaintedCursor::Move)));
}

/// In a dark theme as in a light one every drawn pointer is white in a black edge, unlike the Pen's.
#[test]
fn the_drawn_pointers_are_white_with_a_black_edge_in_every_theme() {
    let mut d = Driver::demo();
    let drawn = [
        PaintedCursor::tool(craft::behavior::IconId::new("pointer_slip"), egui::vec2(12.0, 12.0), None),
        PaintedCursor::Hand,
        PaintedCursor::Move,
        PaintedCursor::zoom(false),
    ];
    for theme in ["darkest", "light"] {
        d.ok("ui.set", json!({"theme": theme}));
        d.frames(3);
        let env = Env::of_root(&d.harness.ctx);
        for cursor in &drawn {
            let image = painted_image(&env, cursor, 2.0).expect("the pointer has an image");
            let solid: Vec<&[u8]> = image.rgba.as_chunks::<4>().0.iter().map(|p| p.as_slice()).filter(|p| p[3] > 200).collect();
            let dark = solid.iter().filter(|p| p[0] < 40).count();
            let light = solid.iter().filter(|p| p[0] > 215).count();
            let white_body = light > solid.len() / 4;
            assert!(white_body && dark > 0, "{cursor:?} in {theme}: {dark} dark, {light} light of {}", solid.len());
        }
    }
}
