//! The Pen tool's pointer: the same nib over the Timeline as over a monitor, drawn black with a white edge.

use craft::behavior::{Cursor, CursorBadge, PaintedCursor};
use craft::ui::primitives::{ToolIcon, painted_image};
use craft::ui::runtime::cursor::current;
use craft::ui::runtime::env::Env;
use serde_json::json;

use crate::support::{Drive, Launch, builder, demo_session, driver};

driver!(Driver);

fn pen(badge: Option<CursorBadge>) -> PaintedCursor {
    PaintedCursor::tool(ToolIcon::Pen.icon(), egui::vec2(0.0, 24.0), badge)
}

impl Driver {
    fn demo() -> Self {
        let mut d = Driver::open(demo_session(), builder());
        d.frames(3);
        d
    }

    fn pointer_at(&mut self, x: f64, y: f64) -> Option<Cursor> {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(egui::pos2(x as f32, y as f32)));
        self.frames(3);
        current(&self.harness.ctx)
    }
}

/// Regression: over the Timeline the Pen showed a plain crosshair, unlike over the Program monitor.
#[test]
fn the_pen_shows_its_nib_over_the_timeline() {
    let mut d = Driver::demo();
    let seq = d.exec("sequence.inspect", json!({}));
    let audio = seq["audio"][0]["items"][0]["clip"].as_u64().unwrap();
    d.ok("ui.set", json!({"tool": "Pen"}));
    d.frames(3);
    let line = d.expect_rect(&format!("timeline.clip.{audio}.volume"));
    let clip = d.expect_rect(&format!("timeline.clip.{audio}"));
    let x = line[0] + line[2] * 0.5;
    assert_eq!(d.pointer_at(x, line[1] + line[3] * 0.5), Some(Cursor::Painted(pen(Some(CursorBadge::Add)))), "a click adds a key");
    assert_eq!(d.pointer_at(x, clip[1] + clip[3] - 2.0), Some(Cursor::Painted(pen(None))), "over the clip, off its line");
}

/// The painted tool pointers carry no accent colour, in a light theme as in a dark one: they are black with a white
/// edge, so they read on dark and on light ground alike.
#[test]
fn tool_pointers_are_black_with_a_white_edge_in_every_theme() {
    let mut d = Driver::demo();
    for theme in ["darkest", "light"] {
        d.ok("ui.set", json!({"theme": theme}));
        d.frames(3);
        let env = Env::of_root(&d.harness.ctx);
        for cursor in [pen(None), pen(Some(CursorBadge::Add))] {
            let image = painted_image(&env, &cursor, 2.0).expect("the pointer has an image");
            let solid: Vec<&[u8]> = image.rgba.as_chunks::<4>().0.iter().map(|p| p.as_slice()).filter(|p| p[3] > 200).collect();
            assert!(solid.iter().all(|p| p[0].abs_diff(p[1]) < 8 && p[1].abs_diff(p[2]) < 8), "no hue in {theme}");
            let dark = solid.iter().filter(|p| p[0] < 40).count();
            let light = solid.iter().filter(|p| p[0] > 215).count();
            assert!(dark > 0 && light > dark / 2, "a dark mark with a light edge in {theme}: {dark} dark, {light} light");
        }
    }
}
