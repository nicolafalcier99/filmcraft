//! How loud the Source monitor plays: one volume for every source clip, kept in the preferences (`audio.sourceVolume`).
//! It is for listening only: no clip, sequence or export takes it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use craft::behavior::EditEvent;
use craft::ui::contract::{Bind, Props as _, Show as _};
use craft::ui::runtime::env::{UnitKind, with_env};
use craft::ui::text::{FieldLook, NumberField};
use craft::ui::value_drag::{AngleDial, DialDrag, DialSize};
use filmcraft_engine::autosave::SOURCE_VOLUME;
use serde_json::json;

use crate::FilmcraftApp;

/// The volume as sound that is already playing reads it, so a turn of the dial is heard at once.
#[derive(Clone)]
pub(crate) struct Level(Arc<AtomicU32>);

impl Default for Level {
    fn default() -> Self {
        Self(Arc::new(AtomicU32::new(1.0_f32.to_bits())))
    }
}

impl Level {
    fn set(&self, db: f64) {
        self.0.store(gain(db).to_bits(), Ordering::Relaxed);
    }

    fn gain(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    /// `fill` at this volume, gliding over one buffer to a new one, so that it does not click.
    pub(crate) fn over(&self, mut fill: impl FnMut(&mut [f32], usize) + Send + 'static) -> Box<dyn FnMut(&mut [f32], usize) + Send> {
        let level = self.clone();
        let mut from = level.gain();
        Box::new(move |buf, channels| {
            fill(buf, channels);
            let to = level.gain();
            let channels = channels.max(1);
            let step = (to - from) / (buf.len() / channels).max(1) as f32;
            let mut now = from;
            for frame in buf.chunks_mut(channels) {
                now += step;
                for sample in frame {
                    *sample *= now;
                }
            }
            from = to;
        })
    }
}

/// The gain of `db`: silence at the bottom of the range.
fn gain(db: f64) -> f32 {
    if db <= *SOURCE_VOLUME.start() { 0.0 } else { 10_f64.powf(db / 20.0) as f32 }
}

/// The volume (dB): as the running turn of the dial has it, else the kept one.
fn volume(app: &FilmcraftApp) -> f64 {
    app.source_playback.turning.unwrap_or(app.session.prefs.audio.source_volume)
}

/// Gives the sound that plays the volume of now, once per frame and before a sound starts.
pub(crate) fn follow(app: &FilmcraftApp) {
    app.source_playback.level.set(volume(app));
}

/// The dial and the number of the Source volume. They are one value: each shows what the other sets. A click of the mouse
/// wheel on either sets 0 dB, the clip as it is.
pub(super) fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    let db = volume(app);
    let label = tl!("Source Volume");
    let dial = with_env(
        ui,
        |overrides| {
            overrides.values.set(DialSize::Inline);
        },
        |ui| {
            AngleDial::new(Bind::given(db).reset(0.0))
                .label(label)
                .range(SOURCE_VOLUME)
                .step(1.0)
                .drag(DialDrag::Relative)
                .sweep(135.0)
                .value_text(format!("{db:.1} dB"))
                .tooltip(tl!("Volume of every clip in the Source panel, for listening only (drag; wheel click: 0 dB)"))
                .automation_key("source.volume")
                .show(ui)
        },
    );
    let field = NumberField::new(label, Bind::given(Some(db)))
        .plain_edit(true)
        .look(FieldLook::Inline)
        .unit_kind(UnitKind::Decibels)
        .range(SOURCE_VOLUME)
        .step(0.1)
        .automation_key("source.volume.value")
        .show(ui);
    let wheel_click = ui.input(|i| {
        let at = i.pointer.interact_pos().filter(|_| i.pointer.button_clicked(egui::PointerButton::Middle));
        at.is_some_and(|at| dial.response.rect.contains(at) || field.edit.response.rect.contains(at))
    });
    for event in dial.events.into_iter().chain(field.edit.events.into_iter().filter_map(|event| event.filter_map(|value| value))) {
        match event {
            EditEvent::Update { value, .. } => app.source_playback.turning = Some(value),
            EditEvent::Commit { after, .. } | EditEvent::Set { after, .. } => keep(app, after),
            EditEvent::Cancel { .. } => app.source_playback.turning = None,
            _ => {}
        }
    }
    if wheel_click {
        keep(app, 0.0);
    }
    follow(app);
}

/// Sets the volume and keeps it for every source clip from now on.
fn keep(app: &mut FilmcraftApp, db: f64) {
    app.source_playback.turning = None;
    if let Err(error) = app.session.execute("prefs.set", json!({"key": "audio.sourceVolume", "value": db})) {
        app.ui.status = error.to_string();
    }
}
