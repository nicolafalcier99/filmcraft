//! Craft Link: the system drag that carries `.craftlink` FILES out of the window, so a sequence dragged
//! from the Project panel drops into EffectCraft (or Finder) like a file. Ported from EffectCraft's
//! `apps/effectcraft/src/drag_out.rs` (CraftLink/done2/E-DRAG-port.md).
//!
//! The interface only asks (`filmcraft_ui_egui::craft_link_drag`); it calls [`start_file_drag`] through
//! `HostHooks::start_file_drag` once a frame while a request waits. macOS: AppKit's dragging session
//! through `objc2-app-kit`, whose calls used here are all safe (the workspace forbids `unsafe`):
//! - the view is the key window's content view (the winit view egui draws in);
//! - the event is `NSApp.currentEvent`, which must be a left-mouse down or drag (AppKit refuses to start
//!   a drag from any other event, and its exception would end the process), else the request waits;
//! - each file is an `NSURL` (a pasteboard writer) in its own `NSDraggingItem`;
//! - the source must conform to `NSDraggingSource`: defining our own class would need `unsafe`, so it is
//!   a hidden `NSTableView` (an AppKit class that conforms) told to allow Copy, inside and outside the
//!   app. It is never shown or put in a window.
//!
//! No drag image yet: giving the item contents is `unsafe` in `objc2-app-kit` 0.3, so the pointer shows
//! the system's copy badge only. Other platforms: not built yet; the request is answered with an error
//! the status line shows.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
thread_local! {
    /// The source of the drag that runs, kept alive until the next one starts.
    static SOURCE: std::cell::RefCell<Option<objc2::rc::Retained<objc2_app_kit::NSTableView>>> = const { std::cell::RefCell::new(None) };
}

/// Start a system drag of `files` from the window, from the mouse event being handled now.
#[cfg(target_os = "macos")]
pub fn start_file_drag(files: &[PathBuf]) -> Result<(), String> {
    use filmcraft_ui_egui::craft_link_drag::NOT_IN_DRAG;
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSDragOperation, NSDraggingItem, NSDraggingSource, NSEventType, NSPasteboardWriting, NSTableView};
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSURL};

    if files.is_empty() {
        return Err("there are no files to drag".to_string());
    }
    let mtm = MainThreadMarker::new().ok_or_else(|| "a drag starts on the main thread only".to_string())?;
    let ns_app = NSApplication::sharedApplication(mtm);
    let event = ns_app.currentEvent().ok_or_else(|| NOT_IN_DRAG.to_string())?;
    let kind = event.r#type();
    if kind != NSEventType::LeftMouseDragged && kind != NSEventType::LeftMouseDown {
        return Err(NOT_IN_DRAG.to_string());
    }
    let window = ns_app.keyWindow().or_else(|| ns_app.mainWindow()).ok_or_else(|| "the window is not in front".to_string())?;
    let view = window.contentView().ok_or_else(|| "the window has no view".to_string())?;
    let at = event.locationInWindow();
    let mut items: Vec<Retained<NSDraggingItem>> = Vec::with_capacity(files.len());
    for (i, path) in files.iter().enumerate() {
        let url = NSURL::from_file_path(path).ok_or_else(|| format!("not a file path: {}", path.display()))?;
        let writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*url);
        let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
        // stacked a little, as several dragged files are
        let step = 6.0 * i as f64;
        item.setDraggingFrame(NSRect::new(NSPoint::new(at.x + step, at.y - step), NSSize::new(32.0, 32.0)));
        items.push(item);
    }
    let items = NSArray::from_retained_slice(&items);
    let source = NSTableView::new(mtm);
    let copy = NSDragOperation::Copy | NSDragOperation::Generic;
    source.setDraggingSourceOperationMask_forLocal(copy, false);
    source.setDraggingSourceOperationMask_forLocal(copy, true);
    let source_ref: &ProtocolObject<dyn NSDraggingSource> = ProtocolObject::from_ref(&*source);
    let _session = view.beginDraggingSessionWithItems_event_source(&items, &event, source_ref);
    SOURCE.with(|s| *s.borrow_mut() = Some(source));
    Ok(())
}

/// Not built on this platform yet.
#[cfg(not(target_os = "macos"))]
pub fn start_file_drag(files: &[PathBuf]) -> Result<(), String> {
    let _ = files;
    Err("dragging a sequence out of the window is macOS only for now; use Edit > Copy as Craft Link".to_string())
}
