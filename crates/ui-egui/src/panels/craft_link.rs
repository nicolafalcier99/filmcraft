//! Craft Link: Import EffectCraft Composition (a hosted form). An `.ecproj` chosen with the file dialog, or handed
//! over by a drop on the bin ([`route`] with `project`), is listed with `link.listTargets`; Import runs
//! `link.importComposition` with the compositions left ticked.
//!
//! Listing starts EffectCraft's helper and has it read the project, which can take seconds, and the one client of
//! the process is also behind the lock a frame being rendered holds. So that wait is spent on a thread
//! ([`reach_helper`]), which asks what `link.listTargets` asks (the same client, the same `open`) and hands the
//! answer over; the window's thread never waits for the helper to list. Only where no thread can be started is the
//! command itself run, at once. Nothing here changes the project but `link.importComposition`.
//!
//! Automation ids: `craftLinkImport.project`, `craftLinkImport.status`, `craftLinkImport.retry`,
//! `craftLinkImport.target.<row>` (rows count from 0, in the order listed), `craftLinkImport.ok` (Import),
//! `craftLinkImport.cancel`. Enter imports, Escape cancels, as in every form dialog.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use craft::host::{PickRequest, Picked};
use craft::ui::contract::Bind;
use craft::ui::patterns::form_dialogs::{DialogFields, HostedParamDialog, Param, ParamDialog, ParamKind, ParamResult};
use serde_json::{Value, json};

use super::command_forms::{Accepted, ActionDone, FormOwner};
use crate::FilmcraftApp;

/// The engine command that lists the compositions of an EffectCraft project: `{"project": path}`. Run here only
/// when no thread can be started; else the thread asks the helper the same question.
pub(crate) const LIST: &str = "link.listTargets";
/// The engine command that makes compositions linked bin items: `{"project": path, "targets": [id]}`, with
/// `"bin": id` when they go into a bin. From a menu, a shortcut or a drop it comes without `targets`, and is this
/// form's entry point ([`route`]).
pub(crate) const IMPORT: &str = "link.importComposition";
/// The form's key: the prefix of its automation ids.
const KEY: &str = "craftLinkImport";
/// Extension of an EffectCraft project, without the dot.
const PROJECT_EXTENSION: &str = "ecproj";
/// The most compositions the form lists: each is a row drawn every pass, and the count comes from a file.
const MOST_ROWS: usize = 200;
/// The most characters of a composition's name a row shows.
const MOST_NAME: usize = 80;
/// The most characters of a sentence from the helper or the engine the status line shows.
const MOST_SENTENCE: usize = 400;

/// Text that came from a project file or from the helper, as one line a row can hold: control characters (a line
/// break in a name) become spaces, and what is past `most` characters is cut.
fn one_line(text: &str, most: usize) -> String {
    let mut line: String = text.chars().take(most).map(|c| if c.is_control() { ' ' } else { c }).collect();
    if text.chars().nth(most).is_some() {
        line.push('…');
    }
    line
}

/// A project chosen in the file dialog, until the next pass opens the form for it (the pick's answer has no `Context`).
struct Chosen {
    project: String,
    bin: Option<u64>,
    /// The document the pick was asked in: `bin` names an item of it.
    epoch: u64,
}

static CHOSEN: Mutex<Option<Chosen>> = Mutex::new(None);

/// One composition as `link.listTargets` answered it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    id: String,
    name: String,
    width: u64,
    height: u64,
    /// Frame rate as a fraction; a zero denominator when the answer had none.
    rate: (u64, u64),
    frames: i64,
}

impl Target {
    /// Reads one row of the answer: the link protocol's `TargetInfo` (`id`, `name`, `width`, `height`,
    /// `frameRate: {num, den}`, `frames`). A row without an id is not a composition that can be imported.
    fn of(row: &Value) -> Option<Self> {
        let id = match &row["id"] {
            Value::String(id) => id.clone(),
            Value::Number(id) => id.to_string(),
            _ => return None,
        };
        if id.is_empty() {
            return None;
        }
        let rate = &row["frameRate"];
        let rate = match (rate["num"].as_u64(), rate["den"].as_u64(), rate.as_f64()) {
            (Some(num), Some(den), _) => (num, den),
            // a plain number of frames a second, kept to three decimals
            (_, _, Some(fps)) if fps.is_finite() && fps > 0.0 => ((fps * 1000.0).round() as u64, 1000),
            _ => (0, 0),
        };
        Some(Self {
            name: one_line(row["name"].as_str().filter(|name| !name.is_empty()).unwrap_or(&id), MOST_NAME),
            width: row["width"].as_u64().unwrap_or_default(),
            height: row["height"].as_u64().unwrap_or_default(),
            rate,
            frames: row["frames"].as_i64().unwrap_or_default(),
            id,
        })
    }

    /// One composition as the helper answered `open`: the same fields [`Self::of`] reads from the command's answer.
    #[cfg(not(target_arch = "wasm32"))]
    fn of_info(info: &craft_link::TargetInfo) -> Option<Self> {
        if info.id.is_empty() {
            return None;
        }
        let name = if info.name.is_empty() { &info.id } else { &info.name };
        Some(Self {
            id: info.id.clone(),
            name: one_line(name, MOST_NAME),
            width: u64::from(info.width),
            height: u64::from(info.height),
            rate: (u64::from(info.frame_rate.num), u64::from(info.frame_rate.den)),
            frames: info.frames,
        })
    }

    /// The row's words: name, size, frame rate and length.
    fn label(&self) -> String {
        tlf!(
            "{name} ({width} × {height}, {fps} fps, {length})",
            name = self.name,
            width = self.width,
            height = self.height,
            fps = fps_text(self.rate),
            length = length_text(self.frames, self.rate)
        )
    }
}

/// A frame rate as people write it: `25`, `29.97`.
fn fps_text((num, den): (u64, u64)) -> String {
    if den == 0 {
        return "0".to_owned();
    }
    if num % den == 0 { (num / den).to_string() } else { format!("{:.2}", num as f64 / den as f64) }
}

/// A length in frames as hours, minutes, seconds and frames, counted at the rate's whole number of frames a second.
fn length_text(frames: i64, (num, den): (u64, u64)) -> String {
    let frames = u64::try_from(frames).unwrap_or_default();
    // the command's answer is JSON: a rate near the largest number must not overflow the rounding
    let a_second = num.saturating_add(den / 2).checked_div(den).map_or(1, |rounded| rounded.max(1));
    let seconds = frames / a_second;
    format!("{:02}:{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60, frames % a_second)
}

/// The compositions in `answer`, or none when it holds no list.
fn targets_of(answer: &Value) -> Option<Vec<Target>> {
    let rows = answer.get("targets").or_else(|| answer.get("compositions")).unwrap_or(answer);
    Some(rows.as_array()?.iter().filter_map(Target::of).collect())
}

/// The file name of `project`, as the status line names it.
fn file_name(project: &str) -> String {
    Path::new(project).file_name().map_or_else(|| project.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// The key of row `n`'s checkbox.
fn key(n: usize) -> String {
    format!("target.{n}")
}

/// What the form shows under the project's path: the list, and the line that says where it stands.
struct Listing {
    rows: Vec<Target>,
    summary: String,
    /// The helper is being reached: no list yet, and no second attempt beside the running one.
    reading: bool,
}

impl Listing {
    fn reading(project: &str) -> Self {
        Self { rows: Vec::new(), summary: tlf!("Reading the compositions of {name}…", name = file_name(project)), reading: true }
    }

    /// No list: `sentence` says why (EffectCraft Patched was not found, the project could not be read).
    fn failed(sentence: &str) -> Self {
        Self { rows: Vec::new(), summary: one_line(sentence, MOST_SENTENCE), reading: false }
    }

    /// The compositions of `project`, at most [`MOST_ROWS`] of them, and the line that counts them.
    fn listed(project: &str, mut rows: Vec<Target>) -> Self {
        let (name, n) = (file_name(project), rows.len());
        rows.truncate(MOST_ROWS);
        let summary = match n {
            0 => tlf!("{name} has no composition.", name),
            1 => tlf!("{name} has one composition.", name),
            n if n > MOST_ROWS => tlf!("{name} has {n} compositions; the first {listed} are listed. Tick the ones to import.", name, n, listed = MOST_ROWS),
            n => tlf!("{name} has {n} compositions. Tick the ones to import.", name, n),
        };
        Self { rows, summary, reading: false }
    }

    /// `link.listTargets` for `project`, on the calling thread: only for where no thread could be started.
    fn read(app: &mut FilmcraftApp, project: &str) -> Self {
        let answer = match app.session.execute(LIST, json!({"project": project})) {
            Ok(answer) => answer,
            Err(error) => return Self::failed(&error.to_string()),
        };
        match targets_of(&answer) {
            Some(rows) => Self::listed(project, rows),
            None => Self::failed(tl!("EffectCraft answered without a list of compositions.")),
        }
    }

    /// Whether a row starts ticked: the only composition of a project is the one to import.
    fn ticked(&self) -> bool {
        self.rows.len() == 1
    }
}

/// What the thread that reaches the helper leaves: nothing while it runs, then the project's compositions or the
/// sentence that says why there are none.
type Reached = Arc<Mutex<Option<Result<Vec<Target>, String>>>>;

/// Starts EffectCraft's helper (the one client of the process, which `link.listTargets` asks too) and has it read
/// `project`: the compositions it answers with. The error is the sentence the status line shows. Never called on
/// the window's thread: it waits for the helper, and for the client's lock while a frame is being rendered.
#[cfg(not(target_arch = "wasm32"))]
fn reach_helper(project: &Path) -> Result<Vec<Target>, String> {
    let client = craft_link::client::shared(craft_link::App::Effectcraft).map_err(|e| e.to_string())?;
    client.hello().map_err(|e| e.to_string())?;
    let (_, targets) = client.open(project).map_err(|e| e.to_string())?;
    Ok(targets.iter().filter_map(Target::of_info).collect())
}

/// A browser runs no other application.
#[cfg(target_arch = "wasm32")]
fn reach_helper(_: &Path) -> Result<Vec<Target>, String> {
    Err(tl!("Craft Link needs the desktop application: a browser cannot start EffectCraft.").to_string())
}

/// Reaches the helper for `project` on a thread of its own and asks for a repaint when it is done. None when no
/// thread could be started: the caller lists at once.
fn reach_in_background(ctx: &egui::Context, project: &str) -> Option<Reached> {
    let reached = Reached::default();
    let (slot, path, ctx) = (Arc::clone(&reached), std::path::PathBuf::from(project), ctx.clone());
    let started = std::thread::Builder::new().name("craft-link-list".to_owned()).spawn(move || {
        let answer = reach_helper(&path);
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
        ctx.request_repaint();
    });
    started.is_ok().then_some(reached)
}

struct ImportForm {
    /// Absolute path of the `.ecproj`.
    project: String,
    /// The bin the linked items go into; none: where the engine puts an import.
    bin: Option<u64>,
    /// The document the form opened in: another project opened meanwhile closes it.
    epoch: u64,
    /// `timeline.place` params (without `items`) when the form was opened by a drop or a Paste on the Timeline: the
    /// imported compositions are then placed there too.
    place: Option<Value>,
    listing: Arc<Mutex<Listing>>,
    /// The helper being reached, until its answer is taken.
    reaching: Option<Reached>,
    ctx: egui::Context,
}

impl ImportForm {
    /// Starts reading the list; with no thread to wait on, reads it at once.
    fn start(&mut self, app: &mut FilmcraftApp) {
        self.reaching = reach_in_background(&self.ctx, &self.project);
        let listing = if self.reaching.is_some() { Listing::reading(&self.project) } else { Listing::read(app, &self.project) };
        *self.listing.lock().unwrap_or_else(PoisonError::into_inner) = listing;
    }
}

impl FormOwner for ImportForm {
    fn each_pass(&mut self, app: &mut FilmcraftApp, ctx: &egui::Context, form: &mut HostedParamDialog) -> ActionDone {
        if app.session.document_epoch != self.epoch {
            return ActionDone::Close;
        }
        let Some(reaching) = &self.reaching else { return ActionDone::Stay };
        let answer = reaching.lock().unwrap_or_else(PoisonError::into_inner).take();
        match answer {
            // still starting or reading: look again soon, also if the thread's repaint is missed
            None => ctx.request_repaint_after(Duration::from_millis(100)),
            Some(answer) => {
                self.reaching = None;
                let listing = match answer {
                    Ok(rows) => Listing::listed(&self.project, rows),
                    Err(sentence) => Listing::failed(&sentence),
                };
                *self.listing.lock().unwrap_or_else(PoisonError::into_inner) = listing;
                // the ticks of an earlier list are not of this one
                form.refuse(None);
                ctx.request_repaint();
            }
        }
        ActionDone::Stay
    }

    fn action(&mut self, app: &mut FilmcraftApp, form: &mut HostedParamDialog, id: &str) -> ActionDone {
        // one attempt at a time: the button does nothing while the helper is being reached
        if id == "retry" && self.reaching.is_none() {
            let shown = self.listing.lock().unwrap_or_else(PoisonError::into_inner).rows.len();
            for n in 0..shown {
                form.clear_field(&key(n));
            }
            self.start(app);
        }
        ActionDone::Stay
    }

    fn accept(&mut self, app: &mut FilmcraftApp, _: &egui::Context, result: &ParamResult) -> Accepted {
        // exactly the compositions the list showed ticked
        let chosen: Vec<Target> = {
            let listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
            if listing.reading {
                return Accepted::Refused(tl!("The compositions are still being read.").to_string());
            }
            let ticked = listing.ticked();
            listing.rows.iter().enumerate().filter(|(n, _)| result.fields.bool(&key(*n)).unwrap_or(ticked)).map(|(_, target)| target.clone()).collect()
        };
        if chosen.is_empty() {
            return Accepted::Refused(tl!("Tick at least one composition to import.").to_string());
        }
        let asked = chosen.len();
        // one command for all of them: one step to undo
        match app.session.execute(IMPORT, import_params(&self.project, &chosen, self.bin)) {
            Ok(answer) => {
                // `items`: the new bin items; `existing`: compositions the project links already; `errors`: one
                // sentence for each composition that was not imported
                let count = |key: &str| answer.get(key).and_then(Value::as_array).map_or(0, Vec::len);
                let (imported, existing) = (count("items"), count("existing"));
                let failed: Vec<&str> = answer.get("errors").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                // only the counts that have something to say
                let mut parts = Vec::new();
                if imported > 0 || (existing == 0 && failed.is_empty()) {
                    parts.push(tlf!("Imported {n} linked composition(s)", n = imported));
                }
                if existing > 0 {
                    parts.push(tlf!("{n} already linked in this project", n = existing));
                }
                if !failed.is_empty() {
                    parts.push(tlf!("{n} of {asked} not imported: {why}", n = failed.len(), asked, why = failed.join("; ")));
                }
                app.ui.status = parts.join("; ");
                if let Some(place) = &self.place
                    && let Err(error) = place_linked(app, &answer, place)
                {
                    app.ui.status = error;
                }
                Accepted::Close
            }
            // nothing changed: the form stays, with the reason under its rows
            Err(error) => Accepted::Refused(error.to_string()),
        }
    }
}

/// Places what `link.importComposition` answered (`items` new, then `existing`) back to back with `place`, the
/// `timeline.place` params without `items`. Nothing to place, or no sequence open: nothing happens.
fn place_linked(app: &mut FilmcraftApp, answer: &Value, place: &Value) -> Result<(), String> {
    let ids: Vec<u64> =
        ["items", "existing"].iter().flat_map(|key| answer.get(*key).and_then(Value::as_array).into_iter().flatten()).filter_map(Value::as_u64).collect();
    if ids.is_empty() {
        return Ok(());
    }
    if app.session.active_sequence().is_none() {
        // dropped or pasted on the empty Timeline: a new sequence with the first composition's size and rate, the
        // compositions in it back to back, as media dropped there makes one
        return app.session.execute("file.newSequence", json!({"fromItems": ids})).map(|_| ()).map_err(|error| error.to_string());
    }
    let mut params = place.clone();
    params["items"] = json!(ids);
    app.session.execute("timeline.place", params).map(|_| ()).map_err(|error| error.to_string())
}

/// The params of `link.importComposition` for the compositions chosen: their ids under `targets`, in the order
/// listed.
fn import_params(project: &str, chosen: &[Target], bin: Option<u64>) -> Value {
    let targets: Vec<&str> = chosen.iter().map(|target| target.id.as_str()).collect();
    let mut params = json!({"project": project, "targets": targets});
    if let Some(bin) = bin {
        params["bin"] = json!(bin);
    }
    params
}

/// Opens Import EffectCraft Composition for the project file at `project`, the linked items going into `bin` (a bin's
/// item id) when one is named: the entry point of the menu command once a file is chosen, and of an `.ecproj` dropped
/// on the bin. Answers `{"dialog": "craftLinkImport"}`.
pub(crate) fn open_import(app: &mut FilmcraftApp, ctx: &egui::Context, project: &str, bin: Option<u64>) -> Result<Value, String> {
    open_import_placed(app, ctx, project, bin, None)
}

/// [`open_import`] that also places the imported compositions on the active sequence with `place`, the params of
/// `timeline.place` without `items` (`{}`: at the playhead on the targeted tracks): an `.ecproj` dropped or pasted
/// on the Timeline.
pub(crate) fn open_import_placed(app: &mut FilmcraftApp, ctx: &egui::Context, project: &str, bin: Option<u64>, place: Option<Value>) -> Result<Value, String> {
    let project = filmcraft_engine::export_tools::expand_home(project.trim());
    let is_project = Path::new(&project).extension().is_some_and(|extension| extension.eq_ignore_ascii_case(PROJECT_EXTENSION));
    if !is_project {
        return Err(tlf!("{name} is not an EffectCraft project (.ecproj).", name = file_name(&project)));
    }
    let listing = Arc::new(Mutex::new(Listing::reading(&project)));
    let form = HostedParamDialog::command(ctx, KEY, DialogFields::new(), {
        let (listing, project) = (Arc::clone(&listing), project.clone());
        move |fields| {
            let listing = listing.lock().unwrap_or_else(PoisonError::into_inner);
            let mut rows = vec![
                Param::content_line("project", project.clone()).full_width(),
                Param::read_only_text("status", tl!("Status"), listing.summary.clone()).hide_caption().action("retry", tl!("Read Again")),
            ];
            if !listing.rows.is_empty() {
                rows.push(Param::section(tl!("Compositions")));
                rows.extend(listing.rows.iter().enumerate().map(|(n, target)| Param::new(key(n), target.label(), ParamKind::bool(listing.ticked()))));
            }
            let any = !listing.reading && (0..listing.rows.len()).any(|n| fields.bool(&key(n)).unwrap_or(listing.ticked()));
            ParamDialog::command(KEY, tl!("Import EffectCraft Composition"), rows)
                .ok_label(tl!("Import").into())
                .values(Bind::bound(fields))
                .ok_enabled(any)
                .shaped(super::command_forms::width(super::command_forms::MENU_DIALOG))
        }
    });
    let mut owner = ImportForm { project, bin, epoch: app.session.document_epoch, place, listing, reaching: None, ctx: ctx.clone() };
    owner.start(app);
    super::command_forms::open(app, ctx, form, Box::new(owner))
}

/// Asks for the `.ecproj` with the app's file dialog; [`poll`] opens the form for the file chosen.
fn choose_project(app: &mut FilmcraftApp, bin: Option<u64>) -> Result<Value, String> {
    let epoch = app.session.document_epoch;
    let request = PickRequest::open("craftLink").title(tl!("Import EffectCraft Composition")).filter(tl!("EffectCraft Project"), &[PROJECT_EXTENSION]);
    app.pick(request, move |_, picked| {
        if let Picked::Paths(paths) = picked
            && let Some(path) = paths.first()
        {
            let chosen = Chosen { project: path.to_string_lossy().into_owned(), bin, epoch };
            *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(chosen);
        }
    })
}

/// The menu entry point (File > Craft Link > Import EffectCraft Composition…) and the shortcut: with no composition
/// named, `link.importComposition` asks for the project file, or opens the form for `project`. Returns None for other
/// ids and for a call that names its composition, which goes on to the engine.
/// [`route`] for a command that came from a menu (`menu`); a refusal also shows in the status line.
/// Kept out of `menus::route_command`, whose length clippy's complexity limit watches.
pub fn route_menu(app: &mut FilmcraftApp, ctx: &egui::Context, id: &str, params: &Value, menu: bool) -> Option<Result<Value, String>> {
    if !menu {
        return None;
    }
    let r = route(app, ctx, id, params)?;
    if let Err(e) = &r {
        app.ui.status = e.clone();
    }
    Some(r)
}

pub fn route(app: &mut FilmcraftApp, ctx: &egui::Context, id: &str, params: &Value) -> Option<Result<Value, String>> {
    let named = |key: &str| params.get(key).is_some_and(|value| !value.is_null());
    if id != IMPORT || named("target") || named("targets") {
        return None;
    }
    let enabled = filmcraft_engine::find_command(id).map_or(Ok(()), |c| (c.enabled)(&app.session));
    let bin = params.get("bin").and_then(Value::as_u64);
    Some(enabled.and_then(|_| match params.get("project").and_then(Value::as_str) {
        Some(project) => open_import_placed(app, ctx, project, bin, params.get("place").filter(|place| place.is_object()).cloned()),
        None => choose_project(app, bin),
    }))
}

/// Every pass: open the form for the project the file dialog answered with.
pub(crate) fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let chosen = CHOSEN.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some(chosen) = chosen else { return };
    if chosen.epoch != app.session.document_epoch {
        app.ui.status = tl!("Nothing imported: another project opened meanwhile").into();
        return;
    }
    if let Err(error) = open_import(app, ctx, &chosen.project, chosen.bin) {
        app.ui.status = error;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list is read from what the link protocol writes: a change of either side's field names leaves it empty.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_listing_reads_the_targets_the_link_protocol_writes() {
        let info = craft_link::TargetInfo {
            id: "12".into(),
            name: "Intro".into(),
            width: 1920,
            height: 1080,
            frame_rate: craft_link::Rate { num: 30000, den: 1001 },
            frames: 300,
            has_alpha: true,
            audio: None,
        };
        let answer = json!({"targets": [serde_json::to_value(&info).unwrap()]});
        let rows = targets_of(&answer).expect("a list");
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!((row.id.as_str(), row.name.as_str()), ("12", "Intro"));
        assert_eq!((row.width, row.height, row.rate, row.frames), (1920, 1080, (30000, 1001), 300));
        // the thread's reader and the command's reader list the same composition
        assert_eq!(Target::of_info(&info).as_ref(), Some(row));
        let label = row.label();
        for part in ["Intro", "1920", "1080", "29.97", "00:00:10:00"] {
            assert!(label.contains(part), "{label} names {part}");
        }
    }

    #[test]
    fn an_answer_without_a_list_is_not_an_empty_project() {
        assert!(targets_of(&json!({"stamp": {"size": 1, "mtimeNs": 2}})).is_none());
        assert_eq!(targets_of(&json!({"targets": []})).map(|rows| rows.len()), Some(0));
        // a row that names no composition cannot be imported, so it is not listed
        assert_eq!(targets_of(&json!({"targets": [{"name": "No id"}]})).map(|rows| rows.len()), Some(0));
    }
}
