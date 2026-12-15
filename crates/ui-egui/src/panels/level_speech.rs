//! Level Speech… (Clip ▸ Audio Options): a hosted form around `clip.levelSpeech`. It opens with a
//! dry run of the selected clips, lists what each clip would get (or why it is left alone), measures
//! again when a value changes, and OK runs the command for exactly the clips it opened for.
//!
//! Automation ids: `levelSpeech.count`, `levelSpeech.target`, `levelSpeech.strength`,
//! `levelSpeech.replaceKeyframes`, `levelSpeech.summary`, `levelSpeech.clip.<id>` (a clip to change),
//! `levelSpeech.skipped.<id>` (a clip left alone), `levelSpeech.ok`, `levelSpeech.cancel`.

use std::sync::{Arc, Mutex, PoisonError};

use craft::ui::contract::Bind;
use craft::ui::patterns::form_dialogs::{DialogFields, HostedParamDialog, Param, ParamDialog, ParamKind, ParamResult};
use craft::ui::runtime::memory::{Lifetime, SaveKey};
use serde_json::{Value, json};

use super::command_forms::{self, Accepted, ActionDone, FormOwner};
use crate::FilmcraftApp;

const CMD: &str = "clip.levelSpeech";
/// The most rows one section lists; the rest are counted in one line.
const MAX_ROWS: usize = 200;

/// The values a list was made from: target, strength, replace keyframes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Values {
    target: f64,
    strength: f64,
    replace: bool,
}

/// One clip of the list.
struct Row {
    clip: u64,
    /// `{track} {start} {name}`.
    label: String,
    text: String,
    /// Left alone.
    skipped: bool,
}

/// The planned change of every clip, from a dry run.
#[derive(Default)]
struct Plan {
    rows: Vec<Row>,
    summary: String,
    changed: usize,
    /// The fields hold a strength the list is not of yet: it is made once the value rests.
    measuring: bool,
}

/// How long (seconds) a new strength rests before the list is made for it: the clips are listened to again with their
/// new curve while the window waits, which is too much for every step of a value being stepped, dragged or typed.
const STRENGTH_REST_S: f64 = 0.3;

impl Plan {
    /// A dry run of `clip.levelSpeech` for `clips` with `values`.
    fn make(app: &mut FilmcraftApp, clips: &[u64], values: Values) -> Self {
        let params = json!({"clips": clips, "target": values.target, "strength": values.strength, "replaceKeyframes": values.replace, "dryRun": true});
        match app.session.execute(CMD, params) {
            Ok(listed) => Self::from_result(app, &listed),
            Err(error) => Self { rows: Vec::new(), summary: error.to_string(), changed: 0, measuring: false },
        }
    }

    fn from_result(app: &FilmcraftApp, listed: &Value) -> Self {
        // the clip's start as the timeline writes time; seconds when there is no sequence to ask
        let settings = app.session.active_sequence().map(|q| (q.settings.frame_rate, q.settings.drop_frame));
        let at = |ticks: i64| {
            let t = filmcraft_time::Tick(ticks);
            match settings {
                Some((rate, drop)) => filmcraft_time::format_time(t, rate, drop, filmcraft_time::TimeDisplay::Timecode, 48000),
                None => format!("{:.1} s", t.seconds()),
            }
        };
        let num = |row: &Value, key: &str| row[key].as_f64().unwrap_or_default();
        let rows: Vec<Row> = listed["clips"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|row| {
                let start = at(row["start"].as_i64().unwrap_or_default());
                let label = format!("{} {start} {}", row["track"].as_str().unwrap_or_default(), row["name"].as_str().unwrap_or_default());
                let gain = format!("{:.2}", num(row, "gainDb"));
                match row["skipped"].as_str() {
                    Some("no change needed") => Row {
                        clip: row["clip"].as_u64().unwrap_or_default(),
                        label,
                        text: tlf!("{a} LUFS, gain {g} dB, no change needed", a = format!("{:.1}", num(row, "measuredLufs")), g = gain),
                        skipped: true,
                    },
                    // the engine's reason, looked up with the English text as the key
                    Some(reason) => Row {
                        clip: row["clip"].as_u64().unwrap_or_default(),
                        label,
                        text: crate::i18n::I18N.t(crate::i18n::lang(), reason).to_owned(),
                        skipped: true,
                    },
                    None => {
                        let mut text = tlf!(
                            "{a} → {b} LUFS, gain {g} dB",
                            a = format!("{:.1}", num(row, "measuredLufs")),
                            b = format!("{:.1}", num(row, "resultLufs")),
                            g = gain
                        );
                        let points = row["keyframes"].as_array().map_or(0, Vec::len);
                        if points > 0 {
                            text.push_str(&tlf!(", {k} level points", k = points));
                        }
                        match row["limitedBy"].as_str() {
                            Some("peak") => text.push_str(tl!(", limited by its peak")),
                            Some("boost") => text.push_str(tl!(", limited to +20 dB")),
                            _ => {}
                        }
                        Row { clip: row["clip"].as_u64().unwrap_or_default(), label, text, skipped: false }
                    }
                }
            })
            .collect();
        let changed = rows.iter().filter(|r| !r.skipped).count();
        let summary = tlf!("{n} to change, {m} left alone", n = changed, m = rows.len() - changed);
        Self { rows, summary, changed, measuring: false }
    }
}

/// The rows of one section, at most [`MAX_ROWS`], then a line that counts the rest.
fn section(out: &mut Vec<Param>, title: String, key: &str, rows: &[&Row]) {
    if rows.is_empty() {
        return;
    }
    out.push(Param::section(title));
    out.extend(rows.iter().take(MAX_ROWS).map(|row| Param::read_only_text(format!("{key}.{}", row.clip), row.label.clone(), row.text.clone())));
    if rows.len() > MAX_ROWS {
        out.push(Param::content_line(format!("{key}.more"), tlf!("and {n} more", n = rows.len() - MAX_ROWS)).full_width());
    }
}

struct LevelSpeechForm {
    /// The clips the dialog opened for.
    clips: Vec<u64>,
    /// The document those clips are of: another project opened meanwhile closes the dialog.
    epoch: u64,
    /// The values the list was made from.
    made_from: Values,
    /// A strength that waits to be measured, and the time it was first seen.
    waiting: Option<(f64, f64)>,
    plan: Arc<Mutex<Plan>>,
}

impl LevelSpeechForm {
    fn values(&self, fields: &DialogFields) -> Values {
        Values {
            target: fields.number("target").unwrap_or(self.made_from.target),
            strength: fields.number("strength").unwrap_or(self.made_from.strength),
            replace: fields.bool("replaceKeyframes").unwrap_or(self.made_from.replace),
        }
    }
}

impl FormOwner for LevelSpeechForm {
    fn each_pass(&mut self, app: &mut FilmcraftApp, ctx: &egui::Context, form: &mut HostedParamDialog) -> ActionDone {
        if app.session.document_epoch != self.epoch {
            return ActionDone::Close;
        }
        let values = self.values(form.fields());
        if values == self.made_from {
            // back at the values the list is of
            self.waiting = None;
            self.plan.lock().unwrap_or_else(PoisonError::into_inner).measuring = false;
            return ActionDone::Stay;
        }
        // a new target or check box is answered from what was heard; a new strength is listened to, once it rests
        if values.strength != self.made_from.strength {
            let (now, held) = ctx.input(|i| (i.time, i.pointer.any_down()));
            let rested = match self.waiting {
                Some((strength, since)) if strength == values.strength => !held && now - since >= STRENGTH_REST_S,
                _ => {
                    self.waiting = Some((values.strength, now));
                    false
                }
            };
            if !rested {
                self.plan.lock().unwrap_or_else(PoisonError::into_inner).measuring = true;
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(STRENGTH_REST_S));
                return ActionDone::Stay;
            }
        }
        *self.plan.lock().unwrap_or_else(PoisonError::into_inner) = Plan::make(app, &self.clips, values);
        self.made_from = values;
        self.waiting = None;
        ActionDone::Stay
    }

    fn accept(&mut self, app: &mut FilmcraftApp, ctx: &egui::Context, result: &ParamResult) -> Accepted {
        let v = self.values(&result.fields);
        let params = json!({"clips": self.clips, "target": v.target, "strength": v.strength, "replaceKeyframes": v.replace});
        match app.session.execute(CMD, params) {
            Ok(done) => {
                let n = done["changed"].as_u64().unwrap_or_default();
                let m = done["clips"].as_array().map_or(0, Vec::len).saturating_sub(n as usize);
                app.ui.status =
                    if m == 0 { tlf!("Changed the level of {n} clip(s)", n) } else { tlf!("Changed the level of {n} clip(s); {m} left alone", n, m) };
                result.remember(ctx);
                Accepted::Close
            }
            Err(error) => Accepted::Refused(error.to_string()),
        }
    }
}

/// Open Level Speech for the selected clips. Nothing to level (no audio clip selected): no dialog,
/// the refusal comes back for the status line.
pub(crate) fn open(app: &mut FilmcraftApp, ctx: &egui::Context) -> Result<Value, String> {
    let first = app.session.execute(CMD, json!({"dryRun": true})).map_err(|e| e.to_string())?;
    let clips: Vec<u64> = first["clips"].as_array().into_iter().flatten().filter_map(|r| r["clip"].as_u64()).collect();
    let made_from = Values { target: first["targetLufs"].as_f64().unwrap_or(-23.0), strength: 0.0, replace: false };
    let plan = Arc::new(Mutex::new(Plan::from_result(app, &first)));
    let count = clips.len();
    let form = HostedParamDialog::command(ctx, "levelSpeech", DialogFields::new(), {
        let plan = plan.clone();
        move |fields| {
            let plan = plan.lock().unwrap_or_else(PoisonError::into_inner);
            let mut rows = vec![
                Param::content_line("count", tlf!("{n} audio clip(s) selected.", n = count)).full_width(),
                Param::number("target", tl!("Target loudness (LUFS)"), made_from.target, 0.1, 1).bounds(Some(-40.0), Some(-5.0)),
                Param::number("strength", tl!("Even out inside each clip (%)"), 0.0, 1.0, 0).bounds(Some(0.0), Some(100.0)),
                Param::new("replaceKeyframes", tl!("Replace volume keyframes that are already there"), ParamKind::bool(false)),
                Param::read_only_text("summary", "", if plan.measuring { tl!("Measuring…").to_string() } else { plan.summary.clone() }).full_width(),
            ];
            let (change, alone): (Vec<&Row>, Vec<&Row>) = plan.rows.iter().partition(|r| !r.skipped);
            section(&mut rows, tl!("Change").to_string(), "clip", &change);
            section(&mut rows, tl!("Left Alone").to_string(), "skipped", &alone);
            ParamDialog::command("levelSpeech", tl!("Level Speech"), rows)
                .values(Bind::bound(fields))
                // not while the list is of another strength than the field holds: OK writes what the list shows
                .ok_enabled(plan.changed > 0 && !plan.measuring)
                .remember(SaveKey::new("filmcraft.levelSpeech"))
                .remember_for(Lifetime::Saved)
                .shaped(command_forms::width(command_forms::MENU_DIALOG))
        }
    });
    let owner = LevelSpeechForm { clips, epoch: app.session.document_epoch, made_from, waiting: None, plan };
    command_forms::open(app, ctx, form, Box::new(owner))
}
