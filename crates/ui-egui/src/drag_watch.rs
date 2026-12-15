//! What the log says about a playhead drag the playhead did not follow, and about an interface
//! that redraws with nothing to do.
//!
//! A report that "the playhead does not follow the mouse" could not be reproduced without the
//! mouse and the project it happens with, so the app writes down what it saw. The watch reads
//! the facts of each pass and changes nothing; the app logs what it returns.

use std::collections::BTreeMap;
use std::fmt;

use craft::behavior::CancelReason;

/// How far, in points, the pointer travels with the button down and the playhead still before
/// the drag counts as one the playhead did not follow.
const STALL_PT: f32 = 40.0;
/// A pass this long, in milliseconds, is slow enough to report.
const SLOW_PASS_MS: f64 = 100.0;
/// A press shorter than this, in seconds, is a click, not a drag.
const DRAG_S: f64 = 0.3;
/// How many drags without trouble a run writes down, to compare the others with.
const BASELINE_DRAGS: u8 = 3;
/// The length, in seconds, of the window that redrawing with nothing to do is counted over.
const IDLE_WINDOW_S: f64 = 10.0;
/// This many passes in a window with no input count as redrawing with nothing to do.
const IDLE_PASSES: u32 = 150;
/// The least seconds between two reports of it.
const IDLE_REPORT_GAP_S: f64 = 60.0;
/// The most reports of it in a run.
const IDLE_REPORTS: u8 = 20;
/// The most places that asked for a repaint a window keeps apart.
const CAUSES: usize = 24;

/// The facts of one interface pass, read when it ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    /// The host clock, in seconds.
    pub now: f64,
    /// How long the pass took, in milliseconds.
    pub ms: f64,
    /// The primary button is down.
    pub down: bool,
    /// Where the pointer is along the window, in points.
    pub pointer_x: Option<f32>,
    /// The sequence playhead, in ticks.
    pub playhead: i64,
    /// The sequence plays.
    pub playing: bool,
    /// The pass had input events.
    pub input: bool,
}

/// What the Timeline ruler told the app about its playhead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulerEvent {
    Begin,
    Update,
    Commit,
    Cancel(CancelReason),
}

/// One press during which the playhead moved or the ruler spoke.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragReport {
    /// How long the button was down, in seconds.
    pub seconds: f64,
    pub passes: u32,
    pub mean_ms: f64,
    pub slowest_ms: f64,
    /// How far the pointer travelled sideways, in points.
    pub travel_pt: f32,
    /// The passes the playhead changed in.
    pub followed: u32,
    /// The longest pointer travel, in points, during which the playhead stayed where it was.
    pub stall_pt: f32,
    /// How long that travel took, in seconds.
    pub stall_s: f64,
    /// The playhead moved in the pass the button came up, after such a travel.
    pub moved_on_release: bool,
    /// The sequence played at some point of the press.
    pub playing: bool,
    /// The ruler's begins, updates, commits and cancels.
    pub ruler: [u32; 4],
    /// Why the ruler last cancelled.
    pub cancelled: Option<CancelReason>,
}

impl DragReport {
    /// Whether the drag is one to look at: the playhead stayed behind, a pass was slow or the
    /// ruler's press was cancelled.
    pub fn trouble(&self) -> bool {
        self.stall_pt >= STALL_PT || self.slowest_ms >= SLOW_PASS_MS || self.moved_on_release || self.ruler[3] > 0
    }
}

impl fmt::Display for DragReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [begins, updates, commits, cancels] = self.ruler;
        write!(
            f,
            "playhead drag: {:.1} s, {} passes (mean {:.0} ms, slowest {:.0} ms), pointer moved {:.0} pt, playhead changed in {} passes; \
             longest move it did not follow: {:.0} pt over {:.1} s; moved on release: {}; playing: {}; \
             ruler: {begins} begin, {updates} update, {commits} commit, {cancels} cancel",
            self.seconds,
            self.passes,
            self.mean_ms,
            self.slowest_ms,
            self.travel_pt,
            self.followed,
            self.stall_pt,
            self.stall_s,
            if self.moved_on_release { "yes" } else { "no" },
            if self.playing { "yes" } else { "no" },
        )?;
        match self.cancelled {
            Some(why) => write!(f, " ({why:?})"),
            None => Ok(()),
        }
    }
}

/// A window of time the interface redrew through with no input and nothing playing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IdleReport {
    pub seconds: f64,
    pub passes: u32,
    pub mean_ms: f64,
    /// Who asked for the repaints, the most frequent first, with how often.
    pub asked_by: Vec<(String, u32)>,
}

impl fmt::Display for IdleReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the interface redrew {} times in {:.0} s with no input and nothing playing (mean {:.0} ms a pass); asked by:",
            self.passes, self.seconds, self.mean_ms
        )?;
        if self.asked_by.is_empty() {
            return write!(f, " nothing that was recorded");
        }
        for (who, times) in &self.asked_by {
            write!(f, " [{times} x {who}]")?;
        }
        Ok(())
    }
}

/// What the watch has to say after a pass.
#[derive(Clone, Debug, PartialEq)]
pub enum Report {
    Drag(DragReport),
    Idle(IdleReport),
}

impl Report {
    /// Whether the log takes it as a warning.
    pub fn trouble(&self) -> bool {
        match self {
            Report::Drag(drag) => drag.trouble(),
            Report::Idle(_) => true,
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Report::Drag(drag) => drag.fmt(f),
            Report::Idle(idle) => idle.fmt(f),
        }
    }
}

/// A repaint cause as the log names it: the last parts of the file's path, the line and the reason.
pub fn cause(cause: &egui::RepaintCause) -> String {
    let mut parts: Vec<&str> = cause.file.rsplit(['/', '\\']).take(3).collect();
    parts.reverse();
    let reason = cause.reason.trim();
    if reason.is_empty() { format!("{}:{}", parts.join("/"), cause.line) } else { format!("{}:{} {reason}", parts.join("/"), cause.line) }
}

/// The press under way.
#[derive(Clone, Copy, Debug)]
struct Press {
    started: f64,
    last_x: Option<f32>,
    last_playhead: i64,
    /// The pointer's travel since the playhead last changed, and when it began.
    run_pt: f32,
    run_since: Option<f64>,
    ms: f64,
    report: DragReport,
}

/// The window idle redrawing is counted over.
#[derive(Debug, Default)]
struct Window {
    started: f64,
    passes: u32,
    ms: f64,
    input: u32,
    /// The sequence played or a button was down at some point.
    busy: bool,
    asked_by: BTreeMap<String, u32>,
}

/// What the ruler said since the last pass: its begins, updates, commits and cancels, and why it last cancelled.
#[derive(Clone, Copy, Debug, Default)]
struct Said {
    events: [u32; 4],
    cancelled: Option<CancelReason>,
}

/// Watches the passes for a playhead drag that went wrong and for redrawing with nothing to do.
#[derive(Debug, Default)]
pub struct Watch {
    press: Option<Press>,
    /// The playhead after the last pass.
    playhead: Option<i64>,
    /// The ruler's events since the last pass.
    ruler: Said,
    baselines: u8,
    window: Option<Window>,
    idle_reports: u8,
    idle_reported: Option<f64>,
}

impl Watch {
    /// Notes what the Timeline ruler told the app about its playhead in the running pass.
    pub fn ruler(&mut self, event: RulerEvent) {
        let at = match event {
            RulerEvent::Begin => 0,
            RulerEvent::Update => 1,
            RulerEvent::Commit => 2,
            RulerEvent::Cancel(why) => {
                self.ruler.cancelled = Some(why);
                3
            }
        };
        if let Some(count) = self.ruler.events.get_mut(at) {
            *count = count.saturating_add(1);
        }
    }

    /// Takes the facts of the pass that just ended and returns what is worth writing down.
    /// `asked_by` names who asked for the pass's repaint.
    pub fn pass(&mut self, pass: Pass, asked_by: impl FnOnce() -> Vec<String>) -> Vec<Report> {
        let mut reports = Vec::new();
        let ruler = std::mem::take(&mut self.ruler);
        let before = self.playhead.replace(pass.playhead);
        match (self.press.take(), pass.down) {
            (None, true) => {
                let mut press = Press {
                    started: pass.now,
                    last_x: pass.pointer_x,
                    last_playhead: pass.playhead,
                    run_pt: 0.0,
                    run_since: None,
                    ms: 0.0,
                    report: DragReport::default(),
                };
                // a press on the ruler moves the playhead in its own pass
                press.report.followed = u32::from(before.is_some_and(|before| before != pass.playhead));
                press.count(&pass, ruler);
                self.press = Some(press);
            }
            (Some(mut press), true) => {
                press.step(&pass, ruler);
                self.press = Some(press);
            }
            (Some(press), false) => {
                if let Some(report) = press.end(&pass, ruler) {
                    let trouble = report.trouble();
                    if trouble || self.baselines < BASELINE_DRAGS {
                        self.baselines = self.baselines.saturating_add(u8::from(!trouble));
                        reports.push(Report::Drag(report));
                    }
                }
            }
            (None, false) => {}
        }
        reports.extend(self.idle(&pass, asked_by).map(Report::Idle));
        reports
    }

    /// Counts the pass into the idle window and reports the window when it ends idle.
    fn idle(&mut self, pass: &Pass, asked_by: impl FnOnce() -> Vec<String>) -> Option<IdleReport> {
        let window = self.window.get_or_insert_with(|| Window { started: pass.now, ..Window::default() });
        if pass.now < window.started {
            *window = Window { started: pass.now, ..Window::default() };
        }
        window.passes = window.passes.saturating_add(1);
        window.ms += pass.ms;
        window.input = window.input.saturating_add(u32::from(pass.input));
        window.busy |= pass.playing || pass.down;
        if !pass.input && !window.busy {
            for who in asked_by() {
                if window.asked_by.len() < CAUSES || window.asked_by.contains_key(&who) {
                    let times = window.asked_by.entry(who).or_default();
                    *times = times.saturating_add(1);
                }
            }
        }
        let seconds = pass.now - window.started;
        if seconds < IDLE_WINDOW_S {
            return None;
        }
        let window = self.window.take()?;
        let idle = window.passes >= IDLE_PASSES && !window.busy && window.input.saturating_mul(10) < window.passes;
        let due = self.idle_reports < IDLE_REPORTS && self.idle_reported.is_none_or(|last| pass.now < last || pass.now - last >= IDLE_REPORT_GAP_S);
        if !(idle && due) {
            return None;
        }
        self.idle_reports = self.idle_reports.saturating_add(1);
        self.idle_reported = Some(pass.now);
        let mut asked_by: Vec<(String, u32)> = window.asked_by.into_iter().collect();
        asked_by.sort_by_key(|(_, times)| std::cmp::Reverse(*times));
        asked_by.truncate(5);
        Some(IdleReport { seconds, passes: window.passes, mean_ms: window.ms / f64::from(window.passes.max(1)), asked_by })
    }
}

impl Press {
    /// Counts the pass and the ruler's events of it.
    fn count(&mut self, pass: &Pass, ruler: Said) {
        self.report.passes = self.report.passes.saturating_add(1);
        self.ms += pass.ms;
        self.report.slowest_ms = self.report.slowest_ms.max(pass.ms);
        self.report.playing |= pass.playing;
        for (sum, more) in self.report.ruler.iter_mut().zip(ruler.events) {
            *sum = sum.saturating_add(more);
        }
        self.report.cancelled = ruler.cancelled.or(self.report.cancelled);
    }

    /// A pass with the button down: the pointer's travel, and whether the playhead changed with it.
    fn step(&mut self, pass: &Pass, ruler: Said) {
        self.count(pass, ruler);
        let moved = match (self.last_x, pass.pointer_x) {
            (Some(from), Some(to)) => (to - from).abs(),
            _ => 0.0,
        };
        if pass.pointer_x.is_some() {
            self.last_x = pass.pointer_x;
        }
        self.report.travel_pt += moved;
        if pass.playhead != self.last_playhead {
            self.last_playhead = pass.playhead;
            self.report.followed = self.report.followed.saturating_add(1);
            self.run_pt = 0.0;
            self.run_since = None;
        } else if moved > 0.0 {
            let since = *self.run_since.get_or_insert(pass.now);
            self.run_pt += moved;
            if self.run_pt > self.report.stall_pt {
                self.report.stall_pt = self.run_pt;
                self.report.stall_s = (pass.now - since).max(0.0);
            }
        }
    }

    /// The pass the button came up in. A press that moved no playhead and that the ruler said
    /// nothing about is some other drag, and a short one is a click: neither is reported.
    fn end(mut self, pass: &Pass, ruler: Said) -> Option<DragReport> {
        let (stalled, before) = (self.run_pt >= STALL_PT, self.last_playhead);
        self.step(pass, ruler);
        self.report.moved_on_release = stalled && pass.playhead != before;
        self.report.seconds = (pass.now - self.started).max(0.0);
        self.report.mean_ms = self.ms / f64::from(self.report.passes.max(1));
        let playhead_drag = self.report.followed > 0 || self.report.ruler.iter().any(|events| *events > 0);
        (playhead_drag && self.report.seconds >= DRAG_S).then_some(self.report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(now: f64) -> Pass {
        Pass { now, ms: 5.0, down: false, pointer_x: Some(100.0), playhead: 0, playing: false, input: true }
    }

    /// Runs a press of `passes` passes at 60 a second, the pointer moving 3 pt a pass and the
    /// playhead following it for the first `following` of them, then the release with the playhead
    /// at `released`.
    fn press(watch: &mut Watch, passes: u32, following: u32, released: i64) -> Vec<Report> {
        let mut reports = Vec::new();
        for i in 0..passes {
            let playhead = i64::from(i.min(following)) * 1000;
            let pass = Pass { down: true, pointer_x: Some(100.0 + 3.0 * i as f32), playhead, ..at(f64::from(i) / 60.0) };
            reports.extend(watch.pass(pass, Vec::new));
        }
        reports.extend(watch.pass(Pass { pointer_x: Some(100.0 + 3.0 * passes as f32), playhead: released, ..at(f64::from(passes) / 60.0) }, Vec::new));
        reports
    }

    #[test]
    fn a_drag_the_playhead_follows_is_written_down_without_trouble() {
        let mut watch = Watch::default();
        let reports = press(&mut watch, 60, 60, 59_000);
        let [Report::Drag(drag)] = reports.as_slice() else { panic!("one drag report, got {reports:?}") };
        assert!(!drag.trouble(), "{drag}");
        assert!(drag.followed > 50 && drag.stall_pt < STALL_PT, "{drag}");
    }

    #[test]
    fn a_drag_the_playhead_stops_following_is_trouble() {
        let mut watch = Watch::default();
        // the playhead follows for a third of a second, stays for a second, then jumps on release
        let reports = press(&mut watch, 80, 20, 79_000);
        let [Report::Drag(drag)] = reports.as_slice() else { panic!("one drag report, got {reports:?}") };
        assert!(drag.trouble() && drag.moved_on_release, "{drag}");
        assert!(drag.stall_pt > drag.travel_pt / 2.0 && drag.stall_s > 0.5, "{drag}");
    }

    #[test]
    fn a_drag_the_ruler_cancelled_is_trouble_and_names_why() {
        let mut watch = Watch::default();
        watch.ruler(RulerEvent::Begin);
        watch.ruler(RulerEvent::Cancel(CancelReason::HostChanged));
        let reports = press(&mut watch, 60, 60, 59_000);
        let [Report::Drag(drag)] = reports.as_slice() else { panic!("one drag report, got {reports:?}") };
        assert!(drag.trouble(), "{drag}");
        assert_eq!(drag.cancelled, Some(CancelReason::HostChanged), "{drag}");
        assert!(drag.to_string().contains(&format!("{:?}", CancelReason::HostChanged)), "the line names the reason: {drag}");
    }

    #[test]
    fn a_press_that_moves_no_playhead_is_not_a_playhead_drag() {
        let mut watch = Watch::default();
        assert_eq!(press(&mut watch, 60, 0, 0), Vec::new());
    }

    #[test]
    fn only_the_first_drags_without_trouble_are_written_down() {
        let mut watch = Watch::default();
        let written = (0..10).filter(|_| !press(&mut watch, 60, 60, 59_000).is_empty()).count();
        assert!(written > 0 && written < 10, "{written}");
        assert_eq!(press(&mut watch, 80, 20, 79_000).len(), 1, "a drag with trouble is always written down");
    }

    /// Eleven seconds of passes at 60 a second, each changed by `with`.
    fn idle(with: impl Fn(Pass) -> Pass) -> Vec<Report> {
        let mut watch = Watch::default();
        (0..660u32).flat_map(|i| watch.pass(with(Pass { input: false, ..at(f64::from(i) / 60.0) }), || vec!["panels/clips.rs:76".to_owned()])).collect()
    }

    #[test]
    fn redrawing_with_nothing_to_do_names_who_asked() {
        let reports = idle(|pass| pass);
        let [Report::Idle(report)] = reports.as_slice() else { panic!("one idle report, got {reports:?}") };
        assert!(report.asked_by.iter().any(|(who, times)| who == "panels/clips.rs:76" && *times > 100), "{report}");
        assert_eq!(idle(|pass| Pass { playing: true, ..pass }), Vec::new(), "playing redraws");
        assert_eq!(idle(|pass| Pass { input: true, ..pass }), Vec::new(), "input redraws");
    }
}
