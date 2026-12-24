//! The pointer the window shows after a drag in the Timeline: the tool's own again, never the hand that held the
//! clip. The real `FilmcraftApp` with the demo project.

use crate::support::{Drive, Launch, driver};
use egui::{CursorIcon, Modifiers, Pos2, Rect, pos2, vec2};
use serde_json::json;
use std::sync::{Arc, Mutex};

driver!(Driver);

/// A pointer: the picture's pixels, or the system's icon where the app hands no picture.
#[derive(Clone, Debug, PartialEq)]
enum Pointer {
    Picture(Vec<u8>),
    Icon(CursorIcon),
}

/// The output of the last pass: the picture's address and the pointer it stands for.
type Handed = Arc<Mutex<Option<(Option<usize>, Pointer)>>>;

/// Takes each pass's picture out of the output, so nothing but the app keeps it, as in the running app: the harness
/// would hold it through the next frame.
struct Integration(Handed);

impl egui::Plugin for Integration {
    fn debug_name(&self) -> &'static str {
        "integration"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        let out = &mut output.platform_output;
        let handed = match out.cursor_image.take() {
            Some(image) => (Some(image.rgba.as_ptr() as usize), Pointer::Picture(image.rgba.to_vec())),
            None => (None, Pointer::Icon(out.cursor_icon)),
        };
        *self.0.lock().expect("the output") = Some(handed);
    }
}

/// A window that knows a picture by its address and keeps no hold on it, as `egui-winit`'s does.
struct Window {
    handed: Handed,
    made: Option<(usize, Pointer)>,
    asked: Pointer,
    shown: Pointer,
}

impl Window {
    fn new(d: &mut Driver) -> Self {
        let handed = Handed::default();
        d.harness.ctx.add_plugin(Integration(handed.clone()));
        Self { handed, made: None, asked: Pointer::Icon(CursorIcon::Default), shown: Pointer::Icon(CursorIcon::Default) }
    }

    /// Runs one frame on `event`. A frame's passes reach the window as one output, the last pass's.
    fn frame(&mut self, d: &mut Driver, event: egui::Event) {
        d.harness.input_mut().events.push(event);
        d.frames(1);
        let (at, pointer) = self.handed.lock().expect("the output").take().expect("a pass ran");
        match at {
            Some(at) if self.made.as_ref().is_none_or(|(made, _)| *made != at) => self.made = Some((at, pointer.clone())),
            Some(_) => {}
            None => self.made = None,
        }
        self.shown = self.made.as_ref().map_or_else(|| pointer.clone(), |(_, made)| made.clone());
        self.asked = pointer;
    }
}

fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// Letting go of a clip drops the hand's picture in the first pass of the frame and draws the tool's in the second. The
/// two are close in size, so the new one can get the old one's memory: the window must still see another picture.
#[test]
fn letting_go_of_a_clip_shows_the_rate_stretch_pointer_not_the_hand() {
    let mut stuck = Vec::new();
    for round in 0..8 {
        let mut d = Driver::demo_snap_off();
        let mut window = Window::new(&mut d);
        d.ok("ui.set", json!({"tool": "RateStretch"}));
        d.frames(4);
        let clip = d.app().session.active_sequence().expect("sequence").video_tracks[0].items[0].id.0;
        let [x, y, w, h] = d.expect_rect(&format!("timeline.clip.{clip}")).map(|v| v as f32);
        let from = Rect::from_min_size(pos2(x, y), vec2(w, h)).center();
        window.frame(&mut d, egui::Event::PointerMoved(from));
        let tool = window.shown.clone();
        assert!(matches!(tool, Pointer::Picture(_)), "the tool has a drawn pointer: {tool:?}");
        window.frame(&mut d, button(from, true));
        for step in 1..=5 {
            window.frame(&mut d, egui::Event::PointerMoved(from + vec2(1.6 * step as f32, 0.0)));
        }
        assert_ne!(window.shown, tool, "the drag shows the closed hand");
        // what the rest of a running app holds and lets go, so the hand's memory is the next to be given out
        let mut held: Vec<Vec<u8>> = (0..40).map(|_| vec![1; 5900]).collect();
        held.truncate(40 - round);
        let to = from + vec2(8.0, 0.0);
        window.frame(&mut d, button(to, false));
        for step in 1..=5 {
            window.frame(&mut d, egui::Event::PointerMoved(to + vec2(step as f32, 0.0)));
        }
        assert_eq!(window.asked, tool, "the app asks for the tool's pointer again");
        if window.shown != tool {
            stuck.push(round);
        }
    }
    assert!(stuck.is_empty(), "the window still shows the hand after the release, in rounds {stuck:?} of 8");
}
