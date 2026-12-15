//! The sequences of a project as the targets of a link.
//!
//! [`targets`] is the list a client shows under "Import FilmCraft Sequence...", [`resolve`] finds
//! the sequence a request names. A target's id is the sequence's project item id as text, which
//! stays the same across saves and renames.
//!
//! Both read the project only; nothing here changes the session.

use craft_link::{AudioInfo, LinkError, Rate, TargetInfo};
use filmcraft_engine::Session;
use filmcraft_engine::project::{ItemId, Project, ProjectItem, Sequence};
use filmcraft_engine::time::{FrameRate, Tick, TimeRange};

/// What names a sequence in a project: the id of its project item.
pub type SequenceId = ItemId;

/// The sample rate a sequence's audio is offered at. A client asks for the rate it wants with
/// each audio request; this is what the list of targets says.
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;

/// The channels a sequence's audio is served with: stereo.
pub const AUDIO_CHANNELS: u16 = 2;

/// Every sequence of the session's project, in the order of their ids (oldest first).
pub fn targets(session: &Session) -> Vec<TargetInfo> {
    targets_of(&session.project)
}

/// The sequence `target` names in the session's project: by its id as text, else by its exact
/// name.
pub fn resolve(session: &Session, target: &str) -> Result<SequenceId, LinkError> {
    resolve_in(&session.project, target)
}

/// [`targets`] for a project without a session.
///
/// A merged clip is kept as a sequence in the project, but the Project panel shows it as a clip,
/// so it is not offered as one here. [`resolve_in`] still finds it by its id.
pub fn targets_of(project: &Project) -> Vec<TargetInfo> {
    project
        .sequences()
        .filter_map(|item| {
            let seq = item.as_sequence()?;
            if seq.merged.is_some() {
                return None;
            }
            target_info(item, seq)
        })
        .collect()
}

/// [`resolve`] for a project without a session.
///
/// An id wins over a name: with a sequence named `12` and another whose id is 12, the target
/// `12` is the second. Of several sequences with one name, the one with the lowest id is taken.
///
/// Only the id text as [`targets_of`] writes it counts as an id: `007` and `+7` are names (`parse`
/// alone would read both as 7, and a sequence named `007` could never be asked for by its name).
pub fn resolve_in(project: &Project, target: &str) -> Result<SequenceId, LinkError> {
    if let Ok(number) = target.parse::<u64>() {
        let id = ItemId(number);
        if number.to_string() == target && project.sequence(id).is_some() {
            return Ok(id);
        }
    }
    let named = project.sequences().find(|item| item.name == target && item.as_sequence().is_some_and(|seq| seq.merged.is_none()));
    match named {
        Some(item) => Ok(item.id),
        None => Err(LinkError::Remote(format!("the FilmCraft project has no sequence \"{}\" (it may have been deleted)", quoted(target)))),
    }
}

/// The most characters of a target an error message repeats. A target comes from a link file or
/// straight off the pipe, so it can be as long as a request line and hold anything.
const MAX_QUOTED_CHARS: usize = 80;

/// `target` fit to show in one line of an error message: cut to [`MAX_QUOTED_CHARS`] characters
/// (never inside one), control characters as spaces.
fn quoted(target: &str) -> String {
    let mut shown: String = target.chars().take(MAX_QUOTED_CHARS).map(|c| if c.is_control() { ' ' } else { c }).collect();
    if target.chars().nth(MAX_QUOTED_CHARS).is_some() {
        shown.push_str("...");
    }
    shown
}

/// How many frames of `seq` a link serves, from frame 0: the frames an export of the whole
/// sequence renders, a partial last frame included (what `sequence.inspect` calls
/// `durationFrames`). 0 for a sequence with nothing on its tracks.
pub fn frame_count(seq: &Sequence) -> i64 {
    let whole = TimeRange::new(Tick::ZERO, seq.export_end(Tick::ZERO));
    let (first, end) = filmcraft_engine::export::frame_span(seq.settings.frame_rate, whole);
    end.saturating_sub(first).max(0)
}

/// What the list of targets says about the audio of `seq`: `None` for a sequence without audio
/// tracks. A sequence with audio tracks and no clips on them has audio (silence), so sound added
/// later comes through without the client reading the list again.
pub fn audio_info(seq: &Sequence) -> Option<AudioInfo> {
    if seq.audio_tracks.is_empty() {
        return None;
    }
    Some(AudioInfo { sample_rate: AUDIO_SAMPLE_RATE, channels: AUDIO_CHANNELS })
}

/// A sequence frame rate as the link writes it, or `None` when it does not fit (a term past 32
/// bits; a project read from a file never has one, `SequenceSettings::validate` refuses it). A
/// rate that is not positive counts as FilmCraft's default, as everywhere in the editor.
pub fn link_rate(rate: FrameRate) -> Option<Rate> {
    let rate = rate.sane();
    let num = u32::try_from(rate.num).ok()?;
    let den = u32::try_from(rate.den).ok()?;
    Some(Rate { num, den })
}

fn target_info(item: &ProjectItem, seq: &Sequence) -> Option<TargetInfo> {
    let Some(frame_rate) = link_rate(seq.settings.frame_rate) else {
        // Left out instead of listed with a rate that is not its own.
        log::warn!("craft link: sequence {} is not listed: a link cannot carry its frame rate", item.id.0);
        return None;
    };
    Some(TargetInfo {
        id: item.id.0.to_string(),
        name: item.name.clone(),
        width: seq.settings.width,
        height: seq.settings.height,
        frame_rate,
        frames: frame_count(seq),
        has_alpha: true,
        audio: audio_info(seq),
    })
}

#[cfg(test)]
mod tests {
    use filmcraft_engine::project::{MergedClip, SequenceSettings};

    use super::*;

    fn project_with(names: &[&str]) -> (Project, Vec<ItemId>) {
        let mut project = Project::new("Test");
        let ids = names.iter().map(|name| project.new_sequence(name, SequenceSettings::default(), 1, 1, None)).collect();
        (project, ids)
    }

    #[test]
    fn every_sequence_is_listed_under_its_own_id() {
        let (project, ids) = project_with(&["Main", "Titles"]);
        let listed = targets_of(&project);
        assert_eq!(listed.len(), ids.len());
        for (target, id) in listed.iter().zip(&ids) {
            assert_eq!(resolve_in(&project, &target.id).ok(), Some(*id));
            assert_eq!(resolve_in(&project, &target.name).ok(), Some(*id));
            assert!(target.width > 0 && target.height > 0);
            assert!(target.frame_rate.fps() > 0.0);
            assert_eq!(target.frames, 0, "nothing is on the tracks yet");
        }
    }

    #[test]
    fn an_id_wins_over_a_name() {
        let (mut project, ids) = project_with(&["Main"]);
        let main = ids[0];
        // A second sequence, named like the first one's id.
        let other = project.new_sequence(&main.0.to_string(), SequenceSettings::default(), 1, 1, None);
        assert_ne!(other, main);
        assert_eq!(resolve_in(&project, &main.0.to_string()).ok(), Some(main));
        assert_eq!(resolve_in(&project, &other.0.to_string()).ok(), Some(other));
        // Only the id as it is listed is an id: with a zero or a sign in front it is a name.
        let padded = format!("0{}", main.0);
        assert!(resolve_in(&project, &padded).is_err());
        assert!(resolve_in(&project, &format!("+{}", main.0)).is_err());
        let named_padded = project.new_sequence(&padded, SequenceSettings::default(), 1, 1, None);
        assert_eq!(resolve_in(&project, &padded).ok(), Some(named_padded));
    }

    #[test]
    fn an_unknown_target_is_quoted_short_and_on_one_line() {
        let (project, _) = project_with(&["Main"]);
        let long = format!("日本\n{}", "é".repeat(100_000));
        let Err(LinkError::Remote(message)) = resolve_in(&project, &long) else {
            panic!("a target no sequence has must be refused");
        };
        assert!(message.len() < 1024, "{} bytes", message.len());
        assert!(message.contains("日本") && !message.contains('\n'));
    }

    #[test]
    fn a_name_must_match_exactly() {
        let (project, _) = project_with(&["Main"]);
        assert!(resolve_in(&project, "Main").is_ok());
        for wrong in ["main", "Main ", "Mai", "", "999999"] {
            assert!(matches!(resolve_in(&project, wrong), Err(LinkError::Remote(_))), "{wrong:?}");
        }
    }

    #[test]
    fn only_a_sequence_with_audio_tracks_has_audio() {
        let mut project = Project::new("Test");
        let with = project.new_sequence("With", SequenceSettings::default(), 1, 2, None);
        let without = project.new_sequence("Without", SequenceSettings::default(), 1, 0, None);
        let listed = targets_of(&project);
        let audio_of = |id: ItemId| listed.iter().find(|t| t.id == id.0.to_string()).map(|t| t.audio.is_some());
        assert_eq!(audio_of(with), Some(true));
        assert_eq!(audio_of(without), Some(false));
    }

    #[test]
    fn a_merged_clip_is_not_offered_but_its_id_still_resolves() {
        let (mut project, ids) = project_with(&["Main", "Take 4"]);
        let merged = ids[1];
        project.sequence_mut(merged).expect("the sequence just made").merged = Some(MergedClip::default());
        let listed = targets_of(&project);
        assert!(listed.iter().all(|t| t.id != merged.0.to_string()));
        assert_eq!(listed.len(), 1);
        assert_eq!(resolve_in(&project, &merged.0.to_string()).ok(), Some(merged));
        assert!(resolve_in(&project, "Take 4").is_err());
    }

    #[test]
    fn a_rate_a_link_cannot_carry_is_refused_not_rounded() {
        assert!(link_rate(FrameRate::FPS_29_97).is_some_and(|r| r.den == 1001));
        assert!(link_rate(FrameRate { num: i64::from(u32::MAX) + 1, den: 1 }).is_none());
        // Not positive: FilmCraft's default rate, as the editor itself reads it.
        assert_eq!(link_rate(FrameRate { num: 0, den: 0 }), link_rate(FrameRate::default()));
    }
}
