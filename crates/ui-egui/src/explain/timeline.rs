//! The Timeline with its toolbar, ruler and track headers, the audio meters, the Audio Track Mixer and the Audio Clip
//! Mixer.

use super::{Explain, like};

/// The explanation of the button keyed or commanded `key`.
pub(super) fn explain(key: &str) -> Option<Explain> {
    toolbar(key).or_else(|| headers(key)).or_else(|| mixer(key)).or_else(|| clip_mixer(key))
}

/// The timecode, the toolbar and its settings, the ruler and the lines in the Timeline.
fn toolbar(key: &str) -> Option<Explain> {
    Some(match key {
        "timeline.openDemo" => Explain::new(tl!("Closes this project and opens a sample one to try the app. If you have unsaved changes, it asks you first.")),
        "timeline.timecode" => {
            Explain::new(tl!("The time at the playhead. Click to type a new time, or drag to move frame by frame. Shift moves 10 frames at a time."))
        }
        "timeline.ruler" => {
            Explain::new(tl!("Click or drag to move the playhead, the line that marks the current moment. Hold Shift to snap to cuts and markers."))
        }
        "timeline.toggle.nest" => Explain::new(tl!("On: a sequence you add to this one stays one block, called a nest. Off: its single clips are copied in.")),
        "timeline.toggle.snap" => {
            Explain::new(tl!("Turns snapping on or off. When on, things you drag jump to nearby cuts and markers, so they line up exactly."))
        }
        "timeline.toggle.linked" => {
            Explain::new(tl!("When on, clicking a clip also selects the picture or sound linked to it, so edits change both together."))
        }
        "timeline.toggle.marker" => {
            Explain::new(tl!("Adds a marker, a small note flag, at the playhead. If a marker is already there, it opens it for editing."))
        }
        "timeline.toggle.settings" => Explain::new(tl!(
            "Opens display options for the Timeline: pictures on clips, sound shapes, clip names, track heights and the zoom that hides keyframes."
        )),
        "timeline.toggle.dynamicWaveforms" => {
            Explain::new(tl!("Changes how sound shapes are drawn. When on, quiet sound looks taller. The sound itself does not change."))
        }
        "timeline.toggle.centeredWaveforms" => {
            Explain::new(tl!("On: sound shapes sit in the middle of the clip. Off: they stand on the bottom edge and look taller."))
        }
        "timeline.toggle.audioBetweenFrames" => Explain::new(tl!(
            "When on, audio clips you drag alone can sit between video frames, and sound transitions can start and end there, for very exact timing."
        )),
        "timeline.settings.showThumbnails" => Explain::new(tl!("Shows or hides the small pictures on video clips.")),
        "timeline.settings.thumbnails.head" => {
            Explain::new(tl!("Shows one small picture at the start of each video clip.")).needs(tl!("Turn on Show Video Thumbnails first."))
        }
        "timeline.settings.thumbnails.headAndTail" => {
            Explain::new(tl!("Shows a small picture at the start and end of each video clip.")).needs(tl!("Turn on Show Video Thumbnails first."))
        }
        "timeline.settings.thumbnails.continuous" => {
            Explain::new(tl!("Fills each video clip with small pictures along its length.")).needs(tl!("Turn on Show Video Thumbnails first."))
        }
        "timeline.settings.showWaveforms" => Explain::new(tl!("Shows or hides the waveform, the drawing of loud and quiet, on audio clips.")),
        "timeline.settings.showVideoNames" => Explain::new(tl!("Shows or hides the names on video clips.")),
        "timeline.settings.showAudioNames" => Explain::new(tl!("Shows or hides the names on audio clips.")),
        "timeline.settings.showThroughEdits" => Explain::new(tl!("Marks cuts where the two parts still continue each other, so nothing changes at that cut.")),
        "timeline.settings.hideKeyframesFromZoom" => {
            Explain::new(tl!("Hides keyframe points, and transitions on low tracks, at this zoom and when you zoom out further. Zoom in to see them again."))
        }
        "timeline.settings.showDuplicateFrameMarkers" => Explain::new(tl!("Marks clips that show the same source pictures more than once.")),
        "timeline.settings.expandAll" => Explain::new(tl!("Sets all video and audio tracks to the same tall height.")),
        "timeline.settings.minimizeAll" => Explain::new(tl!("Makes all video and audio tracks as short as possible.")),
        "timeline.mix.volume" => Explain::new(tl!("Sets the volume of the whole sequence in dB (decibels, a unit of loudness). Type a number or drag.")),
        key if like("timeline.clip.*.volume", key) => Explain::new(tl!(
            "Drag the line to change this clip's volume, with Shift for all selected audio clips. Drag a point to move it. Shift-click selects more. The Pen adds points."
        )),
        key if like("timeline.track.*.lane", key) => Explain::new(tl!(
            "Drag up or down to change this track setting. With the Pen tool, a click adds a keyframe (a saved value), so it can change over time."
        )),
        "timecode.addRow" => Explain::new(tl!("Adds another time display to this panel. Right-click a display to choose what it shows.")),
        _ => return None,
    })
}

/// The buttons at the start of each track.
fn headers(key: &str) -> Option<Explain> {
    Some(match key {
        key if like("timeline.captionTrack.*.name", key) => Explain::new(tl!("The name of this caption track. Right-click to delete caption tracks.")),
        key if like("timeline.captionTrack.*.color", key) => {
            Explain::new(tl!("Opens a list of colors. A caption track cannot take a color yet: picking one only shows an error."))
        }
        key if like("timeline.captionTrack.*.enabled", key) => Explain::new(tl!("Shows or hides the captions of this track.")),
        key if like("timeline.captionTrack.*.locked", key) => {
            Explain::new(tl!("Locks this caption track, so edits leave its captions as they are. Click again to unlock it."))
        }
        key if like("timeline.captionTrack.*.sourcePatch", key) => Explain::new(tl!("The label of this caption track. Clicking it does nothing.")),
        key if like("timeline.captionTrack.*.target", key) => Explain::new(tl!("Caption tracks cannot be chosen as a target. This spot does nothing.")),
        key if like("timeline.track.*.name", key) => Explain::new(tl!(
            "The name of this track. Double-click: all video tracks, or all audio tracks, get taller or shorter. Right-click to add or delete tracks."
        )),
        key if like("timeline.track.*.color", key) => Explain::new(tl!("Opens a list of colors to mark this track.")),
        key if like("timeline.track.*.locked", key) => Explain::new(if cfg!(target_os = "macos") {
            tl!("Locks this track, so edits leave its clips as they are. Shift-click: all tracks of this type. Cmd-click two locks: also all between them.")
        } else {
            tl!("Locks this track, so edits leave its clips as they are. Shift-click: all tracks of this type. Ctrl-click two locks: also all between them.")
        }),
        key if like("timeline.track.*.enabled", key) => Explain::new(if cfg!(target_os = "macos") {
            tl!("Shows or hides this video track, also in exports. Alt or Option-click: show only this one. Shift-click: all. Cmd-click two: also all between.")
        } else {
            tl!(
                "Shows or hides this video track, also in exports. Alt or Option-click: show only this one. Shift-click: all. Ctrl-click two: also all between."
            )
        }),
        key if like("timeline.track.*.muted", key) => Explain::new(if cfg!(target_os = "macos") {
            tl!(
                "Silences this track or plays it again, also in exports. Alt or Option-click: only this one plays. Shift-click: all. Cmd-click two: also all between."
            )
        } else {
            tl!(
                "Silences this track or plays it again, also in exports. Alt or Option-click: only this one plays. Shift-click: all. Ctrl-click two: also all between."
            )
        }),
        key if like("timeline.track.*.solo", key) => Explain::new(if cfg!(target_os = "macos") {
            tl!(
                "Only soloed tracks are heard, also in exports. If it is off, Alt or Option-click solos it alone. Shift-click: all. Cmd-click two: also all between."
            )
        } else {
            tl!(
                "Only soloed tracks are heard, also in exports. If it is off, Alt or Option-click solos it alone. Shift-click: all. Ctrl-click two: also all between."
            )
        }),
        key if like("timeline.track.*.syncLock", key) => Explain::new(if cfg!(target_os = "macos") {
            tl!(
                "When on, later clips on this track move along when an edit adds or removes time elsewhere. Shift-click: all of this type. Cmd-click two: also all between."
            )
        } else {
            tl!(
                "When on, later clips on this track move along when an edit adds or removes time elsewhere. Shift-click: all of this type. Ctrl-click two: also all between."
            )
        }),
        key if like("timeline.track.*.target", key) => Explain::new(if cfg!(target_os = "macos") {
            tl!(
                "Lift (remove the marked part), Add Edit (cut) and similar commands use this track. Shift-click: all of this type. Cmd-click two: also all between."
            )
        } else {
            tl!(
                "Lift (remove the marked part), Add Edit (cut) and similar commands use this track. Shift-click: all of this type. Ctrl-click two: also all between."
            )
        }),
        key if like("timeline.track.*.sourcePatch", key) => Explain::new(tl!(
            "Insert and Overwrite put a new clip's picture or sound on this track. Only one video and one audio track can be on. Click again to turn it off."
        )),
        key if like("timeline.track.*.voiceover", key) => Explain::new(tl!(
            "Records your microphone here from the playhead, or from In to Out if both are set. Replaces sound there. Click again to stop. Right-click: settings."
        )),
        key if like("timeline.track.*.keyframes", key) => {
            Explain::new(tl!("Chooses what the line on this track changes: clip keyframes (saved values over time), or a track setting like Volume."))
        }
        _ => return None,
    })
}

/// The strip and the part of a key `mixer.<strip>.<part>`.
fn strip_part<'a>(prefix: &str, key: &'a str) -> Option<(&'a str, &'a str)> {
    key.strip_prefix(prefix)?.split_once('.')
}

/// Whether `part` is `<kind><number>` itself, such as a slot and not a row of its menu.
fn is_slot(part: &str, kind: &str) -> bool {
    part.strip_prefix(kind).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The Audio Track Mixer.
fn mixer(key: &str) -> Option<Explain> {
    Some(match key {
        "mixer.showEffects" => Explain::new(tl!("Shows or hides the slots for audio effects and sends (copies of a track's sound) on each track.")),
        "mixer.menu" => Explain::new(tl!("Opens a menu to choose which tracks the mixer shows, and whether meters show only the recording input.")),
        "mixer.showHide.all" => Explain::new(tl!("Shows every track in the mixer again.")),
        "mixer.showHide.ok" => return None,
        key if like("mixer.showHide.*", key) => Explain::new(tl!("Shows or hides this track in the mixer. The sound does not change.")),
        "mixer.transport.markers.goToIn" => {
            Explain::new(tl!("Moves the playhead to the In point, where your marked part begins. Without one, it goes to the start."))
        }
        "mixer.transport.markers.goToOut" => {
            Explain::new(tl!("Moves the playhead to the Out point, where your marked part ends. Without one, it goes to the end."))
        }
        "mixer.transport.playback.toggle" => Explain::new(tl!("Plays the sequence, or stops it if it is playing.")),
        "mixer.transport.playback.inToOut" => {
            Explain::new(tl!("Plays your marked part, from the In point to the Out point. Without them, it plays from the playhead to the end."))
        }
        "mixer.transport.playback.loop" => {
            Explain::new(tl!("Turns repeat on or off. When on, the marked part (In to Out) plays again and again, or the whole sequence if nothing is marked."))
        }
        "mixer.transport.voiceover.recordToggle" => Explain::new(tl!(
            "Records your microphone, replacing sound there: on the track with R on, else on a targeted track, else on the first. Click again to stop."
        )),
        _ => {
            let (strip, part) = strip_part("mixer.", key)?;
            let mix = strip == "Mix";
            match part {
                "mode" => Explain::new(tl!(
                    "Off ignores saved volume and pan changes, Read plays them. Touch and Latch save your moves during playback. Write replaces all, even if you move nothing."
                )),
                "value" if mix => Explain::new(tl!("Sets the volume of the whole sequence in dB (decibels, a unit of loudness). Type a number or drag.")),
                "value" => Explain::new(tl!("Sets this track's volume in dB (decibels, a unit of loudness). Type a number or drag.")),
                "fader" | "fader.track" if mix => {
                    Explain::new(tl!("Drag to change the volume of the whole sequence. Double-click goes back to 0 dB (no change)."))
                }
                "fader" | "fader.track" => Explain::new(tl!("Drag to change this track's volume. Double-click goes back to 0 dB (no change).")),
                // a submix stands alone: the Command or Ctrl click over several tracks is for audio tracks
                "mute" if is_slot(strip, "S") => Explain::new(tl!("Silences this submix (a group of tracks), or lets it play again.")),
                "solo" if is_slot(strip, "S") => {
                    Explain::new(tl!("Solo: only soloed tracks are heard, here this submix (a group of tracks) with the tracks that feed it."))
                }
                "mute" => Explain::new(if cfg!(target_os = "macos") {
                    tl!("Silences this track, or lets it play again. Cmd-click one M, then another, to set all audio tracks between them.")
                } else {
                    tl!("Silences this track, or lets it play again. Ctrl-click one M, then another, to set all audio tracks between them.")
                }),
                "solo" => Explain::new(if cfg!(target_os = "macos") {
                    tl!("Solo: only soloed tracks are heard. Cmd-click one S, then another, to set all audio tracks between them.")
                } else {
                    tl!("Solo: only soloed tracks are heard. Ctrl-click one S, then another, to set all audio tracks between them.")
                }),
                "soloSafe" => Explain::new(tl!("Keeps this submix (a group of tracks), and the tracks that feed it, heard while another track is soloed (S).")),
                "record" => Explain::new(tl!(
                    "Chooses this track for recording your microphone. It does not start recording. If R is on for several tracks, the first one is used."
                )),
                "pan" => Explain::new(tl!("Moves this track's sound between the left and right speaker. Drag it. Double-click puts it in the middle.")),
                "panValue" => Explain::new(tl!("The left and right position as a number: -100 is left, 0 is middle, 100 is right. Type or drag.")),
                "pan51" => Explain::new(tl!("Drag the dot to place this sound around the listener (5.1 speakers). Double-click: front center.")),
                "pan51.center" => Explain::new(tl!("Sets how much of this sound goes to the center speaker.")),
                "pan51.lfe" => Explain::new(tl!("Sets how much of this sound goes to the bass speaker (LFE).")),
                "input" => Explain::new(tl!("Chooses how the clips' left and right sound enters this track, for example left only, or swapped.")),
                "output" => Explain::new(tl!("Chooses where this track's sound goes: the Mix (the final sound) or a submix (a group of tracks).")),
                part if is_slot(part, "fx.") => Explain::new(tl!(
                    "An audio effect slot. Click to add, change or remove an effect. Double-click a filled slot to open the effect's settings, if it has any."
                )),
                part if is_slot(part, "send.") => {
                    Explain::new(tl!("A send slot. Click to add, change or remove a send: a copy of this sound that goes to a submix (a group of tracks)."))
                }
                _ => return None,
            }
        }
    })
}

/// The Audio Clip Mixer: volume and pan are the clip's under the playhead, M and S the whole track's.
fn clip_mixer(key: &str) -> Option<Explain> {
    let (_, part) = strip_part("clipMixer.", key)?;
    Some(match part {
        "mode" => Explain::new(tl!(
            "Touch, Latch and Write save volume and pan moves during playback as keyframes (values over time). Write also replaces ones you do not touch."
        )),
        "mute" => Explain::new(tl!("Silences the whole track, not just one clip. Click again to hear it.")),
        "solo" => Explain::new(tl!("Solo: only soloed tracks are heard. This works on the whole track, not just one clip.")),
        "keyframe" => Explain::new(tl!(
            "When on, volume and pan changes add keyframes (values saved at the playhead). When off, they change the whole clip, unless it has keyframes."
        )),
        "pan" => Explain::new(tl!("Moves the sound of the clip under the playhead to the left or right speaker. Double-click: middle."))
            .needs(tl!("Put the playhead over a turned-on clip on this track.")),
        "panValue" => Explain::new(tl!("The left and right position of the clip under the playhead: -100 is left, 0 is middle, 100 is right."))
            .needs(tl!("Put the playhead over a turned-on clip on this track.")),
        "value" => Explain::new(tl!("Sets the volume of the clip under the playhead in dB (a unit of loudness). Type a number or drag."))
            .needs(tl!("Put the playhead over a turned-on clip on this track.")),
        "fader" | "fader.track" => Explain::new(tl!("Drag to change the volume of the clip under the playhead. Double-click: 0 dB (no change)."))
            .needs(tl!("Put the playhead over a turned-on clip on this track.")),
        _ => return None,
    })
}
