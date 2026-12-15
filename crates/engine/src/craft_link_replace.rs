//! Clip ▸ Replace With EffectCraft Composition (Craft Link, the dynamic link between FilmCraft and
//! EffectCraft).
//!
//! `link.replaceWithComposition` turns the selected video clips of the active sequence, with the
//! audio clips linked to them, into a new EffectCraft project holding one composition: the
//! sequence's size and frame rate, as long as the selection, one layer per clip at the same time
//! and in the same stacking order, each layer pointing at the clip's whole media file. The project
//! is written by EffectCraft itself (its helper, over the link) into a folder `Craft Link` beside
//! the FilmCraft project file, a `.craftlink` file for the composition is written next to it and
//! imported, and the clips are replaced by ONE clip of that linked item over the same span, on the
//! lowest selected video track (its sound on the highest of the linked audio tracks, A1 first).
//!
//! The import and the timeline change are one undo step. The two files stay on disk after Undo,
//! and when the timeline change fails: they are the user's new composition.
//!
//! Refused, each with its own message and before anything is written: a project that has never
//! been saved, clips on a locked track, and clips that are not plain file media played forward at
//! normal speed (nested sequences, subclips, graphics, generated clips, offline or missing media,
//! clips that are linked compositions already, speed changes, frame holds, multi-camera clips).
//!
//! What a clip carries besides its media (effects, motion, opacity, volume, transitions) does not
//! go into the composition.

use std::path::{Path, PathBuf};

use craft_link::{App, CreateLayer, CreateSpec, LinkFile, Rate};
use filmcraft_edit as edit;
use filmcraft_project::{ClipId, ItemId, ItemKind, MediaRef, Track, TrackId, TrackItem};
use filmcraft_time::{FrameRate, Tick};
use serde_json::{Value, json};

use crate::commands::{CommandSpec, bad, clips_p, has_selection};
use crate::{EngineError, Result, Session};

/// The command id.
pub const COMMAND: &str = "link.replaceWithComposition";
/// The menu label and the undo step's name.
pub const LABEL: &str = "Replace With EffectCraft Composition";
/// The folder beside the project file the new EffectCraft projects and their link files go to.
pub const LINK_FOLDER: &str = "Craft Link";

/// The most numbered names tried for a new composition before giving up.
const MAX_NUMBER: u32 = 9_999;
/// The most bytes of the sequence name that go into the composition's name (and so its file name:
/// a file name holds 255 bytes, and the number at the end must stay).
const MAX_SEQUENCE_NAME: usize = 120;

fn other(msg: String) -> EngineError {
    EngineError::Other(format!("{LABEL}: {msg}"))
}

fn link_error(e: craft_link::LinkError) -> EngineError {
    other(e.to_string())
}

/// What the command is going to do, worked out before anything is written.
struct Plan {
    width: u32,
    height: u32,
    rate: Rate,
    /// Length of the selection in sequence frames.
    frames: i64,
    layers: Vec<CreateLayer>,
    /// Every clip that leaves the timeline: the selected video clips and their linked audio.
    remove: Vec<ClipId>,
    /// The audio clips among `remove`: they stay in the timeline when the linked item has no sound.
    sound: Vec<ClipId>,
    /// Where the selection starts in the sequence, and how long it is.
    start: Tick,
    duration: Tick,
    /// The lowest selected video track: the linked clip goes here.
    video_track: TrackId,
    /// The first audio track that held linked audio; None when the selection had no sound.
    audio_track: Option<TrackId>,
}

/// The frame rate as the link carries it.
fn link_rate(rate: FrameRate) -> Result<Rate> {
    let sane = rate.sane();
    match (u32::try_from(sane.num), u32::try_from(sane.den)) {
        (Ok(num), Ok(den)) if num > 0 && den > 0 => Ok(Rate { num, den }),
        _ => Err(other(format!("the sequence frame rate ({}) cannot be used for a composition", rate.label()))),
    }
}

/// V1 / A1 is 1.
fn track_number(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX - 1).saturating_add(1)
}

/// `name` as a file name without extension: characters a file name cannot hold become `_`.
fn file_stem(name: &str) -> String {
    let cleaned: String =
        name.chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    if cleaned.is_empty() { "Linked Comp".to_string() } else { cleaned.to_string() }
}

/// `text` cut to at most `max` bytes, on a character boundary.
fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or(text)
}

/// The first free `<sequence> Linked Comp NN`: the composition's name and its project file in
/// `folder`. `taken` says whether a file is in the way.
fn free_name(folder: &Path, sequence: &str, taken: impl Fn(&Path) -> bool) -> Option<(String, PathBuf)> {
    let sequence = cut(sequence.trim(), MAX_SEQUENCE_NAME).trim_end();
    (1..=MAX_NUMBER)
        .map(|n| if sequence.is_empty() { format!("Linked Comp {n:02}") } else { format!("{sequence} Linked Comp {n:02}") })
        .map(|name| {
            let file = folder.join(format!("{}.{}", file_stem(&name), App::Effectcraft.project_extension()));
            (name, file)
        })
        .find(|(_, file)| !taken(file))
}

/// The `.craftlink` file that goes with a new project file: same folder, same name.
fn link_file_for(project_file: &Path) -> PathBuf {
    project_file.with_extension(craft_link::proto::LINK_EXTENSION)
}

/// The folder the new project goes to: `Craft Link` beside the saved project file.
fn link_folder(s: &Session) -> Result<PathBuf> {
    let saved = s
        .path
        .as_deref()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| other(format!("save the project first: the composition is written to a folder \"{LINK_FOLDER}\" beside the project file")))?;
    let file = std::path::absolute(saved).map_err(|e| other(format!("{saved}: {e}")))?;
    let dir = file.parent().filter(|d| !d.as_os_str().is_empty()).ok_or_else(|| other(format!("{saved}: the project file has no folder")))?;
    Ok(dir.join(LINK_FOLDER))
}

/// The absolute path of the media file of `it`, or why the clip cannot go into a composition.
fn file_media(s: &Session, it: &TrackItem) -> Result<String> {
    let refuse = |why: &str| other(format!("the clip \"{}\" {why}", it.name));
    let only_files = "only clips of media files can go into a composition";
    let pi = s.project.item(it.item).ok_or_else(|| refuse("has no source in the project"))?;
    let media = match &pi.kind {
        ItemKind::Media(m) => m,
        ItemKind::Sequence(_) => return Err(refuse(&format!("is a nested sequence; {only_files}"))),
        ItemKind::Subclip { .. } => return Err(refuse(&format!("is a subclip; {only_files}"))),
        _ => return Err(refuse(&format!("is not a media file; {only_files}"))),
    };
    let stored = match &media.media {
        MediaRef::File { path } => path,
        MediaRef::Generator(_) => return Err(refuse(&format!("is a generated clip; {only_files}"))),
    };
    if craft_link::linkfile::is_link_file(Path::new(stored)) {
        return Err(refuse("is a linked composition already; use Edit Original to change it"));
    }
    if media.offline {
        return Err(refuse("is offline; link its media first"));
    }
    if it.reverse || (it.speed - 1.0).abs() > 1e-9 {
        return Err(refuse("has a speed change, which a new composition cannot hold yet; set it back to 100% forward first"));
    }
    if it.frame_hold.is_some() {
        return Err(refuse("has a frame hold, which a new composition cannot hold yet"));
    }
    if it.multicam.is_some() {
        return Err(refuse(&format!("is a multi-camera clip; {only_files}")));
    }
    let file = s.media.follow(stored).map_err(|e| refuse(&format!("has media that cannot be opened ({e})")))?;
    let path = Path::new(&file);
    if !path.is_absolute() {
        return Err(refuse(&format!("has media without a full path ({file})")));
    }
    if !path.is_file() {
        return Err(refuse(&format!("has media that was not found ({file})")));
    }
    Ok(file)
}

/// The layer a clip becomes. `streams` is (picture, sound).
fn layer(path: String, it: &TrackItem, rate: FrameRate, span_start: Tick, track: i32, streams: (bool, bool)) -> CreateLayer {
    CreateLayer {
        path,
        name: it.name.clone(),
        start_frame: rate.frames_between(span_start, it.start).max(0),
        source_in_seconds: it.source_in.seconds().max(0.0),
        duration_frames: rate.frames_between(it.start, it.end()).max(1),
        track,
        has_video: streams.0,
        has_audio: streams.1,
    }
}

/// An audio clip that is the sound of video clip `v`: linked to it and playing the same file over
/// the same time. It travels as the sound of the picture's layer, not as a layer of its own.
fn sound_of(a: &TrackItem, v: &TrackItem) -> bool {
    a.link.is_some() && a.link == v.link && a.item == v.item && a.start == v.start && a.duration == v.duration && a.source_in == v.source_in
}

/// A clip with the index (0 = V1 / A1) and the id of its track.
type Placed<'a> = (usize, TrackId, &'a TrackItem);

/// The clips of `tracks` that `wanted` picks. A locked track holding one of them is refused: its
/// clips could not be taken out.
fn pick<'a>(tracks: &'a [Track], wanted: impl Fn(&TrackItem) -> bool) -> Result<Vec<Placed<'a>>> {
    let mut out = Vec::new();
    for (index, track) in tracks.iter().enumerate() {
        for it in track.items.iter().filter(|it| wanted(it)) {
            if track.locked {
                return Err(other(format!("the track {} is locked; unlock it first", track.name)));
            }
            out.push((index, track.id, it));
        }
    }
    Ok(out)
}

/// A clip that is not taken but lies in the span on `track`, a track the linked clip goes to:
/// placing the linked clip there would overwrite it.
fn in_the_way<'a>(track: Option<&'a Track>, taken: &[ClipId], start: Tick, end: Tick) -> Option<&'a TrackItem> {
    track?.items.iter().find(|it| !taken.contains(&it.id) && it.start < end && it.end() > start)
}

fn plan(s: &Session, p: &Value) -> Result<Plan> {
    let seq = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let rate = seq.settings.frame_rate;
    let asked = clips_p(s, p);

    // the selected clips on video tracks...
    let video = pick(&seq.video_tracks, |it| asked.contains(&it.id))?;
    if video.is_empty() {
        return Err(bad(COMMAND, "select the video clips to replace"));
    }
    // ...and every audio clip linked to one of them, selected or not
    let links: Vec<u64> = video.iter().filter_map(|(_, _, it)| it.link).collect();
    let audio = pick(&seq.audio_tracks, |it| it.link.is_some_and(|l| links.contains(&l)))?;

    let all = || video.iter().chain(audio.iter()).map(|(_, _, it)| *it);
    let start = all().map(|it| it.start).min().unwrap_or_default();
    let end = all().map(TrackItem::end).max().unwrap_or_default();
    let frames = rate.frames_between(start, end);
    if frames < 1 {
        return Err(other("the selected clips are shorter than one frame".to_string()));
    }

    let mut layers = Vec::new();
    let mut carried: Vec<ClipId> = Vec::new();
    for (index, _, it) in &video {
        let path = file_media(s, it)?;
        let sound: Vec<ClipId> = audio.iter().filter(|(_, _, a)| sound_of(a, it)).map(|(_, _, a)| a.id).collect();
        layers.push(layer(path, it, rate, start, track_number(*index), (true, !sound.is_empty())));
        carried.extend(sound);
    }
    // linked audio that does not sit exactly under its picture (slipped, trimmed apart, another
    // file) is a sound-only layer; audio tracks count downward so they stack below the picture
    for (index, _, it) in &audio {
        let path = file_media(s, it)?;
        if !carried.contains(&it.id) {
            layers.push(layer(path, it, rate, start, -track_number(*index), (false, true)));
        }
    }

    let video_track = video.iter().min_by_key(|(index, _, _)| *index).map(|(_, id, _)| *id).ok_or(EngineError::NoSequence)?;
    let audio_track = audio.iter().min_by_key(|(index, _, _)| *index).map(|(_, id, _)| *id);
    // the linked clip overwrites its span on these two tracks: nothing unselected may lie there
    let remove: Vec<ClipId> = all().map(|it| it.id).collect();
    for track in [seq.track(video_track), audio_track.and_then(|t| seq.track(t))] {
        if let Some(it) = in_the_way(track, &remove, start, end) {
            let on = track.map(|t| t.name.as_str()).unwrap_or_default();
            return Err(other(format!(
                "the clip \"{}\" on {on} lies between the selected clips and is not selected: the linked composition would overwrite it; select it too, or move it first",
                it.name
            )));
        }
    }
    Ok(Plan {
        width: seq.settings.width,
        height: seq.settings.height,
        rate: link_rate(rate)?,
        frames,
        layers,
        remove,
        sound: audio.iter().map(|(_, _, it)| it.id).collect(),
        start,
        duration: end - start,
        video_track,
        audio_track,
    })
}

fn replace_with_composition(s: &mut Session, p: &Value) -> Result<Value> {
    if cfg!(target_arch = "wasm32") {
        return Err(other("this needs the desktop app: EffectCraft runs beside FilmCraft".to_string()));
    }
    let seq_id = s.state.active_sequence.ok_or(EngineError::NoSequence)?;
    // a linked composition is refused first, whatever else is wrong: it is changed in EffectCraft
    let asked = clips_p(s, p);
    let linked = s.active_sequence().and_then(|seq| seq.video_tracks.iter().flat_map(|t| t.items.iter()).find(|it| asked.contains(&it.id) && is_linked(s, it)));
    if let Some(it) = linked {
        return Err(other(format!("the clip \"{}\" is a linked composition already; use Edit Original to change it", it.name)));
    }
    // every refusal comes before the first file is written
    let folder = link_folder(s)?;
    let plan = plan(s, p)?;
    let sequence_name = s.project.item(seq_id).map(|i| i.name.clone()).unwrap_or_default();

    std::fs::create_dir_all(&folder).map_err(|e| other(format!("{}: {e}", folder.display())))?;
    let (name, project_file) = free_name(&folder, &sequence_name, |file| file.exists() || link_file_for(file).exists())
        .ok_or_else(|| other(format!("{}: no free name for a new composition", folder.display())))?;
    let spec = CreateSpec { name, width: plan.width, height: plan.height, frame_rate: plan.rate, frames: plan.frames, layers: plan.layers.clone() };

    // EffectCraft writes the project (its helper process, started here when it is not running yet)
    let client = craft_link::client::shared(App::Effectcraft).map_err(link_error)?;
    let (_, targets) = client.create(&project_file, &spec).map_err(link_error)?;
    let target = targets
        .iter()
        .find(|t| t.name == spec.name)
        .or_else(|| targets.first())
        .ok_or_else(|| other(format!("{}: EffectCraft wrote the project but listed no composition in it", project_file.display())))?;

    let link_file = link_file_for(&project_file);
    LinkFile::new_for(App::Effectcraft, &project_file, &link_file, &target.id, &target.name).write(&link_file).map_err(link_error)?;
    let link_path = link_file.to_str().ok_or_else(|| other(format!("{}: the path is not valid text", link_file.display())))?.to_string();

    let done = s.one_undo_step_or_none(LABEL, |s| {
        let imported = s.execute("file.import", json!({"paths": [link_path.as_str()]}))?;
        let item = imported["items"].as_array().and_then(|a| a.first()).and_then(Value::as_u64).map(ItemId).ok_or_else(|| {
            let errors = imported.get("errors").filter(|e| e.as_array().is_some_and(|a| !a.is_empty())).map(|e| format!(": {e}")).unwrap_or_default();
            other(format!("{link_path} could not be imported{errors}"))
        })?;
        // a linked item without sound (the composition reported none) takes the picture only: the
        // audio clips stay where they are instead of vanishing
        let has_sound = s.project.source_streams(item).1;
        let remove: Vec<ClipId> = plan.remove.iter().copied().filter(|c| has_sound || !plan.sound.contains(c)).collect();
        s.edit_sequence(LABEL, |q, _, st| {
            edit::delete_items(q, &remove);
            st.selection.clear();
            Ok(())
        })?;
        let mut place = json!({
            "item": item.0,
            "time": plan.start.0,
            "sourceIn": 0,
            "duration": plan.duration.0,
            "track": plan.video_track.0,
            "insert": false,
        });
        match plan.audio_track.filter(|_| has_sound) {
            Some(track) => place["audioTrack"] = json!(track.0),
            None => place["audio"] = json!(false),
        }
        let placed = s.execute("timeline.place", place)?;
        let clips: Vec<ClipId> = placed["clips"].as_array().map(|a| a.iter().filter_map(Value::as_u64).map(ClipId).collect()).unwrap_or_default();
        if clips.is_empty() {
            return Err(other("the linked composition could not be placed in the timeline".to_string()));
        }
        s.state.selection = clips.clone();
        Ok((item, clips, remove))
    });
    let (item, clips, replaced) = match done {
        Ok(done) => done,
        // the timeline is as it was; the composition exists and can still be imported by hand
        Err(e) => return Err(EngineError::Other(format!("{e} (the new composition is in {}; the timeline was not changed)", project_file.display()))),
    };

    Ok(json!({
        "project": project_file.to_string_lossy(),
        "link": link_path,
        "composition": {"id": target.id, "name": target.name},
        "item": item.0,
        "clips": clips.iter().map(|c| c.0).collect::<Vec<_>>(),
        "replaced": replaced.iter().map(|c| c.0).collect::<Vec<_>>(),
        // true: the composition has no sound, so the audio clips of the selection were left in place
        "soundKept": replaced.len() < plan.remove.len(),
        "layers": spec.layers.len(),
        "frames": spec.frames,
    }))
}

/// Whether the clip's source is a linked composition already (a `.craftlink` file).
fn is_linked(s: &Session, it: &TrackItem) -> bool {
    let media = s.project.item(it.item).and_then(|pi| pi.as_media()).map(|m| &m.media);
    matches!(media, Some(MediaRef::File { path }) if craft_link::linkfile::is_link_file(Path::new(path)))
}

/// The menu row's rule: selected video clips, none of them a linked composition already (that
/// one is changed with Edit Original, as the command itself says when it is asked anyway).
fn can_replace(s: &Session) -> std::result::Result<(), String> {
    has_selection(s)?;
    let seq = s.active_sequence().ok_or("no sequence")?;
    let video: Vec<&TrackItem> = seq.video_tracks.iter().flat_map(|t| t.items.iter()).filter(|it| s.state.selection.contains(&it.id)).collect();
    if video.is_empty() {
        return Err("no video clips selected".into());
    }
    if video.iter().any(|it| is_linked(s, it)) {
        return Err("a selected clip is a linked composition already; use Edit Original to change it".into());
    }
    Ok(())
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: COMMAND,
        label: LABEL,
        menu: &["Clip"],
        shortcut: None,
        params: r#"{"clips":[id]?} (the selected video clips and the audio linked to them become one EffectCraft composition, linked back as one clip)"#,
        enabled: can_replace,
        run: replace_with_composition,
        journal: true,
        named: crate::commands::NamedKeys::NONE,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_composition_name_becomes_a_file_name() {
        assert_eq!(file_stem("Intro Linked Comp 01"), "Intro Linked Comp 01");
        assert_eq!(file_stem("a/b:c Linked Comp 02"), "a_b_c Linked Comp 02");
        assert_eq!(file_stem("  .hidden. "), "hidden");
        assert_eq!(file_stem(" . "), "Linked Comp");
    }

    #[test]
    fn the_first_free_number_is_taken() {
        let folder = Path::new("/projects/Craft Link");
        let (name, file) = free_name(folder, "Intro", |_| false).unwrap();
        assert_eq!(name, "Intro Linked Comp 01");
        assert_eq!(file, folder.join("Intro Linked Comp 01.ecproj"));

        let second = folder.join("Intro Linked Comp 02.ecproj");
        let (name, file) = free_name(folder, "Intro", |f| f != second.as_path()).unwrap();
        assert_eq!(name, "Intro Linked Comp 02");
        assert_eq!(file, second);

        assert_eq!(free_name(folder, "  ", |_| false).unwrap().0, "Linked Comp 01");
        assert!(free_name(folder, "Intro", |_| true).is_none());
    }

    #[test]
    fn the_link_file_sits_beside_the_project_with_its_name() {
        // a dot in the name is not an extension
        let project = Path::new("/p/Craft Link/v1.2 Linked Comp 01.ecproj");
        assert_eq!(link_file_for(project), Path::new("/p/Craft Link/v1.2 Linked Comp 01.craftlink"));
    }

    #[test]
    fn frame_rates_cross_the_link_as_fractions() {
        assert_eq!(link_rate(FrameRate::new(25, 1)).unwrap(), Rate { num: 25, den: 1 });
        assert_eq!(link_rate(FrameRate::new(30000, 1001)).unwrap(), Rate { num: 30000, den: 1001 });
    }

    #[test]
    fn tracks_count_from_one() {
        assert_eq!(track_number(0), 1);
        assert_eq!(track_number(2), 3);
        assert_eq!(track_number(usize::MAX), i32::MAX);
    }
}
