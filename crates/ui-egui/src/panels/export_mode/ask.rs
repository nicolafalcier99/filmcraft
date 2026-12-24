//! The questions and warnings of the exports the window starts (the Export page, the queue, Quick Export): it asks before
//! a file is replaced, as an export is queued and again as the queue starts, and shows what an export says about itself. An export started by command does neither: its answer
//! has both.
//!
//! Automation ids: the question is `export.replace` (`.ok`, `.cancel`), the window `export.warnings` (`.close`).

use std::collections::HashMap;

use craft::ui::dialog::{DialogId, DialogResult, Prompt, PromptChoice, StandardPrompt};
use craft::ui::sections::{DialogRole, FooterButton};
use filmcraft_engine::export_tools::{QueueStatus, RENAMED_WARNING, REPLACES_WARNING, ReplacedFile, SINGLE_FRAME_WARNING, queue_replaces};
use serde_json::{Value, json};

use crate::FilmcraftApp;

/// The most names listed in one question or one window.
const NAMED: usize = 6;

/// An export command of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// The Export page's Export button.
    Export,
    /// The Export page's Send to Queue.
    Queue,
    /// Quick Export.
    Quick,
}

impl Start {
    fn command(self) -> &'static str {
        match self {
            Self::Export => "file.exportMedia",
            Self::Queue => "export.queue.add",
            Self::Quick => "export.quick",
        }
    }
}

/// An export the window started and has not told the end of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Followed {
    Job(u64),
    Queued(u64),
}

/// What Replace does.
enum Asked {
    /// Starts an export, which replaces these files.
    Export(Start, Value, Vec<ReplacedFile>),
    /// Runs a command that starts the queue, in which these exports replace these files.
    Queue(&'static str, Value, Vec<(u64, Vec<ReplacedFile>)>),
}

/// The open question and the exports whose warnings are still to come.
#[derive(Default)]
pub(crate) struct ExportAsk {
    question: Option<(DialogId, Asked)>,
    /// The files each queued export may replace, as they were when the user agreed: another file under the name of one is
    /// asked about again.
    agreed: HashMap<u64, Vec<ReplacedFile>>,
    followed: Vec<Followed>,
}

/// What an export said about itself: the file and one warning.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExportWarning {
    pub file: String,
    pub warning: String,
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// Starts an export, or first asks when it would replace a file. `agreed` is a path the user has agreed to replace
/// already, in the save dialog.
pub(crate) fn start(app: &mut FilmcraftApp, ctx: &egui::Context, start: Start, params: Value, agreed: Option<&str>) {
    let (path, mut replaces) = replaced(app, &params);
    if start == Start::Queue && is_queued(app, &path) {
        // a name another queued export writes gets a number in the queue, so nothing is replaced
        replaces.clear();
    }
    let known = agreed.map(file_name);
    if replaces.iter().all(|file| Some(&file.name) == known.as_ref()) {
        run(app, start, params, replaces);
        return;
    }
    let names: Vec<String> = replaces.iter().map(|file| file.name.clone()).collect();
    ask(app, ctx, &names, Asked::Export(start, params, replaces));
}

/// Runs `command`, which starts the queue (Start, or Retry of a row), or first asks when an export in it would replace a
/// file made while it waited, or since the user agreed to replace the one of its name.
pub(super) fn start_queue(app: &mut FilmcraftApp, ctx: &egui::Context, command: &'static str, params: Value) {
    let queue = &app.session.export_queue.items;
    app.export_ask.agreed.retain(|id, _| queue.iter().any(|item| item.id == *id));
    let replaces = queue_replaces(&app.session, params["id"].as_u64());
    let is_new = |id: &u64, file: &ReplacedFile| !app.export_ask.agreed.get(id).is_some_and(|agreed| agreed.contains(file));
    let mut names: Vec<String> = Vec::new();
    for (id, files) in &replaces {
        for file in files.iter().filter(|file| is_new(id, file)) {
            if !names.contains(&file.name) {
                names.push(file.name.clone());
            }
        }
    }
    if names.is_empty() {
        super::queue::run(app, command, params);
    } else {
        ask(app, ctx, &names, Asked::Queue(command, params, replaces));
    }
}

/// Opens the question about replacing the files `names`. Cancel is the default answer (Enter), as Escape is.
fn ask(app: &mut FilmcraftApp, ctx: &egui::Context, names: &[String], asked: Asked) {
    let [first, more @ ..] = names else { return };
    let mut prompt = StandardPrompt::replace_file(first.clone(), None).default_choice(PromptChoice::Cancel).automation_key("export.replace");
    if !more.is_empty() {
        prompt = prompt.paragraph(tlf!("These files are replaced too: {names}", names = listed(more)));
    }
    let id = super::super::dialogs::host(ctx).with(|host| host.open(prompt.instance("export.replace")));
    app.export_ask.question = Some((id, asked));
}

/// Whether an export in the queue writes or has written `path`.
fn is_queued(app: &FilmcraftApp, path: &str) -> bool {
    use QueueStatus::{Done, Encoding, Ready};
    app.session.export_queue.items.iter().any(|item| matches!(item.status, Ready | Encoding | Done) && item.settings.path == path)
}

/// The path an export with `params` writes, with its version number, and the files it would replace; none
/// when the export is refused, which it says itself.
fn replaced(app: &mut FilmcraftApp, params: &Value) -> (String, Vec<ReplacedFile>) {
    let mut params = params.clone();
    params["checkFiles"] = json!(true);
    let resolved = app.session.execute("export.resolve", params).unwrap_or_default();
    let path = resolved["path"].as_str().unwrap_or_default();
    let names = resolved["replaces"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let files = names.map(|name| ReplacedFile::now(&app.session, path, name.to_owned())).collect();
    (path.to_owned(), files)
}

fn listed(names: &[String]) -> String {
    let shown = names[..names.len().min(NAMED)].join(", ");
    match names.len().saturating_sub(NAMED) {
        0 => shown,
        more => tlf!("{names} and {more} more", names = shown, more),
    }
}

/// Starts the export. `agreed` are the files the user agreed to replace.
fn run(app: &mut FilmcraftApp, start: Start, params: Value, agreed: Vec<ReplacedFile>) {
    let reply = match app.session.execute(start.command(), params) {
        Ok(reply) => reply,
        Err(error) => {
            app.ui.status = error.to_string();
            return;
        }
    };
    let path = reply["path"].as_str().unwrap_or_default();
    match start {
        Start::Export => app.ui.status = tlf!("Exporting {path}", path),
        Start::Queue => app.ui.status = tl!("Added to the export queue").into(),
        Start::Quick => app.ui.status = tlf!("Quick Export: {path}", path),
    }
    if start != Start::Quick {
        // a typed version number is used once: the next export takes the next free one
        app.ui.export.version_typed = None;
    }
    if let Some(job) = reply["job"].as_u64() {
        app.export_ask.followed.push(Followed::Job(job));
    }
    follow_queued(app, &reply);
    let id = reply["added"].as_array().and_then(|ids| ids.first()?.as_u64());
    let queued = id.and_then(|id| app.session.export_queue.items.iter().find(|item| item.id == id)).map(|item| item.settings.path.clone());
    let file = file_name(queued.as_deref().unwrap_or(path));
    let warnings = reply["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str);
    // the user has just agreed to these files, and the Export page itself warns of a range of one frame
    let agreed_to = |warning: &str| warning.strip_prefix(REPLACES_WARNING).is_some_and(|name| agreed.iter().any(|agreed| agreed.name == name));
    let known = |warning: &str| agreed_to(warning) || start != Start::Quick && warning == SINGLE_FRAME_WARNING;
    let warnings: Vec<_> = warnings.filter(|warning| !known(warning)).map(str::to_owned).collect();
    if let Some(id) = id {
        app.export_ask.agreed.insert(id, agreed);
    }
    tell(app, &file, warnings);
}

/// Shows the warnings the queued exports in `reply` (`added`) end with.
pub(crate) fn follow_queued(app: &mut FilmcraftApp, reply: &Value) {
    for id in reply["added"].as_array().into_iter().flatten().filter_map(Value::as_u64) {
        follow_item(app, id);
    }
}

/// Shows the warnings the queued export `id` ends with.
pub(crate) fn follow_item(app: &mut FilmcraftApp, id: u64) {
    if !app.export_ask.followed.contains(&Followed::Queued(id)) {
        app.export_ask.followed.push(Followed::Queued(id));
    }
}

fn tell(app: &mut FilmcraftApp, file: &str, warnings: Vec<String>) {
    app.ui.export_warnings.extend(warnings.into_iter().map(|warning| ExportWarning { file: file.to_owned(), warning: warning_text(&warning) }));
}

/// An engine warning in the interface language. The range and the queue's name are told in the window's words: the
/// engine's name its command parameters.
pub(super) fn warning_text(warning: &str) -> String {
    if let Some(name) = warning.strip_prefix(REPLACES_WARNING) {
        return tlf!("Replaces the existing file {name}", name);
    }
    match warning {
        SINGLE_FRAME_WARNING => tl!("Only 1 frame is exported: the In and Out points are that close.").to_owned(),
        RENAMED_WARNING => tl!("Another export in the queue has the name you chose, so this one got a number. Both are kept.").to_owned(),
        other => crate::i18n::t(other).to_owned(),
    }
}

/// Every frame: acts on the answer to the question, and collects the warnings of the exports that ended.
pub(crate) fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if let Some((id, ..)) = app.export_ask.question
        && let Some(answer) = super::super::dialogs::host(ctx).with(|host| host.take_by_id::<StandardPrompt>(id))
        && let Some((_, asked)) = app.export_ask.question.take()
    {
        let replace = matches!(answer, DialogResult::Ok(answer) if answer.choice == PromptChoice::Proceed);
        match asked {
            Asked::Export(start, params, files) if replace => run(app, start, params, files),
            // back to where the name can be changed
            Asked::Export(Start::Quick, ..) => app.ui.export.quick_open = true,
            Asked::Queue(command, params, files) if replace => {
                app.export_ask.agreed.extend(files);
                super::queue::run(app, command, params);
            }
            Asked::Export(..) | Asked::Queue(..) => {}
        }
    }
    let followed = std::mem::take(&mut app.export_ask.followed);
    for export in followed {
        match ended(app, export) {
            None => app.export_ask.followed.push(export),
            Some((file, warnings)) => tell(app, &file, warnings),
        }
    }
}

/// The file and the warnings of an export that has ended, `None` while it waits or runs. One that is gone or was
/// cancelled has none.
fn ended(app: &FilmcraftApp, export: Followed) -> Option<(String, Vec<String>)> {
    let nothing = Some(Default::default());
    let (id, file) = match export {
        Followed::Job(id) => (id, None),
        Followed::Queued(id) => {
            let Some(item) = app.session.export_queue.items.iter().find(|item| item.id == id) else { return nothing };
            match item.status {
                QueueStatus::Ready | QueueStatus::Encoding => return None,
                QueueStatus::Cancelled => return nothing,
                _ => {}
            }
            let Some(job) = item.job else { return nothing };
            (job, Some(file_name(&item.settings.path)))
        }
    };
    let Some(job) = app.session.jobs.iter().find(|job| job.id == id) else { return nothing };
    let result = job.result.lock().unwrap_or_else(|e| e.into_inner());
    let warnings = match result.as_ref()? {
        Ok(report) => report.warnings.clone(),
        Err(reason) if reason == crate::jobs::CANCELLED => return nothing,
        Err(_) => job.progress.warnings.lock().unwrap_or_else(|e| e.into_inner()).clone(),
    };
    Some((file.unwrap_or_else(|| crate::i18n::t(&job.label).to_owned()), warnings))
}

/// The window listing what the exports said about themselves, until Close or Escape. It waits while the mouse is held
/// down: an export can end in the middle of a drag.
pub(crate) fn show_warnings(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    let told = &app.ui.export_warnings;
    if told.is_empty() || ui.input(|input| input.pointer.any_down()) {
        return;
    }
    let mut lines: Vec<String> = told.iter().take(NAMED).map(|told| format!("{}: {}", told.file, told.warning)).collect();
    if let more @ 1.. = told.len().saturating_sub(NAMED) {
        lines.push(tlf!("and {more} more, in the Events panel", more));
    }
    let mut still_open = true;
    let prompt = Prompt::new(tl!("Export Warnings"), tl!("Not everything about these exports is as you may expect:"))
        .lines(lines.into_iter().map(Into::into))
        .automation_key("export.warnings")
        .opened(craft::ui::contract::Bind::bound(&mut still_open))
        .answers([FooterButton::new(tl!("Close"), DialogRole::Cancel).key("close")]);
    let answer = craft::ui::runtime::env::with_env(ui, super::super::dialogs::small_window, |ui| prompt.show(ui));
    if answer.picked.is_some() || answer.closed.is_some() || !still_open {
        app.ui.export_warnings.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_engine::{Job, JobKind};

    /// The warnings an export ends with are shown once, also those of one that failed; not those of a cancelled one.
    #[test]
    fn an_export_the_window_started_tells_its_warnings_as_it_ends() {
        let ctx = egui::Context::default();
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default(), &ctx);
        let warned = |text: &str| vec![text.to_owned()];
        for id in 1..=4 {
            app.session.jobs.push(Job::new(id, format!("Export {id}.mp4"), JobKind::Export));
        }
        app.export_ask.followed = vec![Followed::Job(1), Followed::Job(2), Followed::Job(3)];
        poll(&mut app, &ctx);
        assert!(app.ui.export_warnings.is_empty(), "they run");
        let report = |text| Ok(filmcraft_engine::export::Report { warnings: warned(text), ..Default::default() });
        let end = |app: &FilmcraftApp, at: usize, result| *app.session.jobs[at].result.lock().unwrap() = Some(result);
        end(&app, 0, report("software encoder"));
        *app.session.jobs[1].progress.warnings.lock().unwrap() = warned("before it failed");
        end(&app, 1, Err("disk full".to_owned()));
        *app.session.jobs[2].progress.warnings.lock().unwrap() = warned("before it was cancelled");
        end(&app, 2, Err(crate::jobs::CANCELLED.to_owned()));
        end(&app, 3, report("a command started this one"));
        for _ in 0..2 {
            poll(&mut app, &ctx);
        }
        let told: Vec<_> = app.ui.export_warnings.iter().map(|told| told.warning.as_str()).collect();
        assert_eq!(told, ["software encoder", "before it failed"]);
    }
}
