//! The `mouse.*` preferences as the Timeline reads them.

use craft::timeline::ui::{BodyDrag, ClipClick, EndDrag, GestureKeys};
use filmcraft_engine::settings::{BodyJob, ClickJob, EndJob, HeldKeys, MousePrefs};

/// What each held key does on the lane's clips.
pub(super) fn gesture_keys(mouse: &MousePrefs) -> GestureKeys {
    let end = |job| match job {
        EndJob::Same => EndDrag::Same,
        EndJob::InPlace => EndDrag::InPlace,
        EndJob::Ripple => EndDrag::Ripple,
        EndJob::OneSide => EndDrag::OneSide,
    };
    let body = |job| match job {
        BodyJob::Move => BodyDrag::Move,
        BodyJob::TrackOnly => BodyDrag::TrackOnly,
        BodyJob::Copy => BodyDrag::Copy,
        BodyJob::Insert => BodyDrag::Insert,
    };
    let click = |job| match job {
        ClickJob::Select => ClipClick::Select,
        ClickJob::Toggle => ClipClick::Toggle,
        ClickJob::OneSide => ClipClick::OneSide,
        ClickJob::ToggleOneSide => ClipClick::ToggleOneSide,
    };
    let each = |keys: HeldKeys<bool>| [keys.shift, keys.alt, keys.cmd];
    GestureKeys::default()
        .with_end([end(mouse.end.shift), end(mouse.end.alt), end(mouse.end.cmd)])
        .with_body([body(mouse.body.shift), body(mouse.body.alt), body(mouse.body.cmd)])
        .with_click([click(mouse.click.shift), click(mouse.click.alt), click(mouse.click.cmd)])
        .with_razor_all_tracks(each(mouse.razor_all_tracks))
        .with_zoom_out(each(mouse.zoom_out))
}

/// Whether one of the keys set in `keys` is held.
pub(super) fn held(keys: HeldKeys<bool>, modifiers: egui::Modifiers) -> bool {
    (keys.shift && modifiers.shift) || (keys.alt && modifiers.alt) || (keys.cmd && modifiers.command)
}
