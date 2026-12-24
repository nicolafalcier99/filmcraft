//! Everything else: titles, graphics and templates, captions and transcripts, markers, history, export, sequence settings,
//! Settings, the Plug-ins panel, the shortcuts window, agents, voice-over and the dialogs.

use super::{Explain, like};

/// The explanation of the button keyed or commanded `key`.
pub(super) fn explain(key: &str) -> Option<Explain> {
    let found = more_buttons(key).or_else(|| {
        dialogs(key)
            .or_else(|| metadata_display(key))
            .or_else(|| windows(key))
            .or_else(|| graphics(key))
            .or_else(|| export(key))
            .or_else(|| text(key))
            .or_else(|| script(key))
            .or_else(|| shortcuts(key))
            .or_else(|| settings(key))
    });
    match found {
        // The shortcuts window waits for the answer to the question it asks under its list, such as that of Reset All. The
        // lookup does not know whether it asks one, so a button with a need of its own names both in its `needs`.
        Some(found) if key.starts_with("shortcuts.") => Some(found.or_needs(tl!("Answer the question below first."))),
        found => found,
    }
}

/// The columns listed in Metadata Display. The name can be neither hidden nor moved, and nothing moves before it.
fn metadata_display(key: &str) -> Option<Explain> {
    let (part, column) = key.strip_prefix("projectDialog.")?.split_once('.')?;
    let is_name = column == "Name";
    Some(match part {
        "field" => Explain::new(tl!("Shows or hides this column in the Project panel.")).needs(tl!("The name is always shown.")),
        "up" => Explain::new(tl!("Moves this column one place earlier in the Project panel.")).needs(if is_name {
            tl!("The name always stays first.")
        } else {
            tl!("Only the name is before it, and the name always stays first.")
        }),
        "down" => Explain::new(tl!("Moves this column one place later in the Project panel.")).needs(if is_name {
            tl!("The name always stays first.")
        } else {
            tl!("It is last already.")
        }),
        _ => return None,
    })
}

/// Dialogs and panels: clips, tracks, media, project and sequence, templates, markers, plug-ins, voice.
fn dialogs(key: &str) -> Option<Explain> {
    Some(match key {
        "audioGain.set" => Explain::new(tl!("Sets the volume boost (gain) of the selected clips to the number in dB, when you press OK.")),
        "audioGain.adjust" => {
            Explain::new(tl!("Adds the number in dB to the gain each selected clip already has, when you press OK. A negative number is quieter."))
        }
        "audioGain.normalizeMax" => Explain::new(tl!("Changes all selected clips by the same amount, so the loudest moment among them reaches this level.")),
        "audioGain.normalizeAll" => Explain::new(tl!("Changes each selected clip on its own, so the loudest moment of every clip reaches this level.")),
        "addTracks.video.amount" => Explain::new(tl!("How many new picture (video) tracks OK adds to the sequence.")),
        "addTracks.audio.amount" => Explain::new(tl!("How many new sound (audio) tracks OK adds to the sequence.")),
        "addTracks.submix.amount" => Explain::new(tl!("How many new submix tracks OK adds. A submix gathers the sound of several tracks.")),
        "addTracks.video.placement" | "addTracks.audio.placement" | "addTracks.submix.placement" => {
            Explain::new(tl!("Chooses where the new tracks go among the tracks you already have.")).needs(tl!("There is no track of this kind yet."))
        }
        "addTracks.audio.type" | "addTracks.submix.type" => {
            Explain::new(tl!("Chooses how many sound channels the new tracks have, for example mono, stereo or 5.1 surround."))
        }
        "deleteTracks.video" | "deleteTracks.audio" | "deleteTracks.captions" => {
            Explain::new(tl!("When ticked, OK deletes the tracks of this kind chosen below, with everything on them. Undo brings them back."))
        }
        "deleteTracks.ok" => {
            Explain::new(tl!("Deletes the tracks chosen above with everything on them. One video and one audio track always stay. Undo brings them back."))
                .needs(tl!("Tick a kind of track first."))
        }
        "searchBin.column" => Explain::new(tl!("Chooses which piece of information about your files the search reads.")),
        "searchBin.operator" => Explain::new(tl!("Chooses how your text must match, for example contains or starts with.")),
        "automate.ok" => Explain::new(tl!(
            "Puts the clips selected in the Project panel into the sequence. With Overwrite Edit they replace what is there. Undo takes it back."
        )),
        "automate.ordering.sort" => Explain::new(tl!("Uses the order the clips have in the project's folders (bins), not the order you clicked them.")),
        "automate.ordering.selection" => Explain::new(tl!("Puts the clips into the sequence in the order you clicked them.")),
        "automate.placement.sequentially" => Explain::new(tl!("Places the clips one after another, starting at the current time.")),
        "automate.placement.unnumberedMarkers" => {
            Explain::new(tl!("Places one clip at each marker of the sequence that has no name. Clips left over are not placed."))
        }
        "automate.method.insert" => Explain::new(tl!("Adds the clips and pushes what is already in the sequence later.")),
        "automate.method.overwrite" => Explain::new(tl!("Puts the clips over what is already there, which replaces that part of the sequence.")),
        "automate.overlapFrames" => {
            Explain::new(tl!("How many frames each clip covers the end of the one before it. Only when the clips are placed one after another."))
        }
        "automate.stillFrames" => Explain::new(tl!("How many frames each still picture lasts in the sequence.")),
        "automate.ignoreAudio" => Explain::new(tl!("Places only the picture of the clips, without their sound.")),
        "automate.ignoreVideo" => Explain::new(tl!("Places only the sound of the clips, without their picture.")),
        "automate.audioTransition" => {
            Explain::new(tl!("Adds the default sound fade where the placed clips meet. Only when the clips are placed one after another."))
        }
        "automate.videoTransition" => {
            Explain::new(tl!("Adds the default picture transition where the placed clips meet. Only when the clips are placed one after another."))
        }
        "sceneDetect.applyCuts" => Explain::new(tl!("Cuts the selected clips where the picture changes to a new shot.")),
        "sceneDetect.createSubclips" => Explain::new(tl!("Makes a folder (bin) with one short clip (subclip) for each shot found.")),
        "sceneDetect.generateMarkers" => Explain::new(tl!("Puts a marker on the selected clips at each place where a new shot starts.")),
        "sceneDetect.sensitivity" | "sceneDetect.sensitivity.field" => {
            Explain::new(tl!("How small a picture change counts as a new shot. A higher number finds more cuts."))
        }
        "sceneDetect.ok" => Explain::new(tl!("Looks through the selected clips for shot changes and does what is ticked above. It runs in the background.")),
        "simplify.removeDisabled" => Explain::new(tl!("Leaves turned off clips out of the simpler copy of the sequence.")),
        "simplify.removeEmptyTracks" => Explain::new(tl!("Leaves tracks with nothing on them out of the simpler copy.")),
        "simplify.closeGaps" => Explain::new(tl!("In the copy, closes the empty spaces where no track has anything.")),
        "simplify.removeVideoEffects" => Explain::new(tl!("Leaves picture effects out of the copy. Position, size and see-through settings stay.")),
        "simplify.removeAudioEffects" => Explain::new(tl!("Leaves sound effects out of the copy. Volume settings stay.")),
        "simplify.removeText" => Explain::new(tl!("Leaves titles, graphics and captions out of the simpler copy.")),
        "simplify.moveClipsDown" => Explain::new(tl!("In the copy, moves picture clips to lower tracks where there is free room.")),
        "simplify.keep.both" => Explain::new(tl!("The copy keeps both picture and sound.")),
        "simplify.keep.video" => Explain::new(tl!("The copy keeps only the picture and drops all sound.")),
        "simplify.keep.audio" => Explain::new(tl!("The copy keeps only the sound and drops all video tracks.")),
        "simplify.ok" => Explain::new(tl!("Makes a new, simpler copy of the sequence with the choices above. Your original sequence does not change.")),
        "transcribe.language" => Explain::new(tl!("Chooses the language that is spoken. With auto, FilmCraft finds it out by itself.")),
        "transcribe.ok" => Explain::new(tl!(
            "Writes out the spoken words of the sequence with their times. A transcript its clips already have is replaced. Undo brings it back."
        )),
        "transcribe.diarize" => Explain::new(tl!("Tries to tell the speakers apart and label who says what.")),
        "transcribe.track" => Explain::new(tl!("Chooses whose speech is written out: the whole mix or one sound track.")),
        "saveTemplate.ok" => {
            Explain::new(tl!("Saves this project as a template, a starting point for new projects. A template with the same name is replaced."))
        }
        "colorMatte.seconds" => Explain::new(tl!("How long the new single color clip lasts.")),
        "sourceSettings.whiteBalance.asShot" => Explain::new(tl!("Uses the color temperature the camera recorded.")),
        "sourceSettings.whiteBalance.custom" => Explain::new(tl!("Lets you set the color temperature and tint yourself.")),
        "sourceSettings.temperature" => {
            Explain::new(tl!("Tells FilmCraft the color of the light in the shot, in kelvin (K). A higher number makes the picture warmer (orange)."))
        }
        "sourceSettings.tint" => Explain::new(tl!("Moves the colors of the picture toward green or toward pink.")),
        "sourceSettings.exposure" => Explain::new(tl!("Makes the raw picture brighter, or darker below 0. One stop more (a whole number) is twice as bright.")),
        "sourceSettings.demosaic.high" => Explain::new(tl!("Turns raw camera data into the picture with the best quality, but slower.")),
        "sourceSettings.demosaic.fast" => Explain::new(tl!("Turns raw camera data into the picture faster, with a little less quality.")),
        "sourceSettings.reset" => Explain::new(tl!("Puts these raw camera settings back to what the camera recorded. It takes effect when you press OK.")),
        "pasteAttributes.position" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied position.")),
        "removeAttributes.position" => Explain::new(tl!("When ticked, OK puts the position of the selected clips back to normal.")),
        "pasteAttributes.scale" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied size.")),
        "removeAttributes.scale" => Explain::new(tl!("When ticked, OK puts the size of the selected clips back to normal.")),
        "pasteAttributes.rotation" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied rotation.")),
        "removeAttributes.rotation" => Explain::new(tl!("When ticked, OK puts the rotation of the selected clips back to normal.")),
        "pasteAttributes.anchor" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied anchor point (the point it turns around).")),
        "removeAttributes.anchor" => {
            Explain::new(tl!("When ticked, OK puts the anchor point (the point it turns around) of the selected clips back to normal."))
        }
        "pasteAttributes.antiFlicker" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied flicker reduction setting.")),
        "removeAttributes.antiFlicker" => Explain::new(tl!("When ticked, OK puts the flicker reduction of the selected clips back to normal.")),
        "pasteAttributes.motionBlur" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied motion blur.")),
        "removeAttributes.motionBlur" => Explain::new(tl!("When ticked, OK puts the motion blur of the selected clips back to normal.")),
        "pasteAttributes.opacity" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied see-through level.")),
        "removeAttributes.opacity" => Explain::new(tl!("When ticked, OK puts the see-through level of the selected clips back to normal.")),
        "pasteAttributes.blend" => {
            Explain::new(tl!("When ticked, Paste gives the selected clips the copied blend mode (how it mixes with the picture below)."))
        }
        "removeAttributes.blend" => {
            Explain::new(tl!("When ticked, OK puts the blend mode (how it mixes with the picture below) of the selected clips back to normal."))
        }
        "pasteAttributes.opacityMasks" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied masks.")),
        "removeAttributes.opacityMasks" => Explain::new(tl!("When ticked, OK deletes the masks of the selected clips. Undo brings them back.")),
        "pasteAttributes.timeRemapping" => Explain::new(tl!(
            "When ticked, Paste copies the Time Remapping number. Playback does not use it yet; the speed set in Speed/Duration is not copied."
        )),
        "removeAttributes.timeRemapping" => {
            Explain::new(tl!("When ticked, OK resets the Time Remapping number. Playback does not use it yet; the speed set in Speed/Duration stays."))
        }
        "pasteAttributes.volume" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied volume.")),
        "removeAttributes.volume" => Explain::new(tl!("When ticked, OK puts the volume of the selected clips back to normal.")),
        "pasteAttributes.channelVolume" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied volume of each channel.")),
        "removeAttributes.channelVolume" => Explain::new(tl!("When ticked, OK puts the volume of each channel of the selected clips back to normal.")),
        "pasteAttributes.panner" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied left and right placement.")),
        "removeAttributes.panner" => Explain::new(tl!("When ticked, OK puts the left and right placement of the selected clips back to normal.")),
        "pasteAttributes.label" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied label color.")),
        "pasteAttributes.markers" => Explain::new(tl!("When ticked, Paste adds the copied clip's markers to the selected clips.")),
        "removeAttributes.markers" => Explain::new(tl!("When ticked, OK deletes the markers on the selected clips. Undo brings them back.")),
        "pasteAttributes.keyframes.maintain" => Explain::new(tl!("Keeps the copied keyframes (points that change a setting over time) at their old spacing.")),
        "pasteAttributes.keyframes.stretch" => {
            Explain::new(tl!("Spreads the copied keyframes (points that change a setting over time) to fit each clip's length."))
        }
        "pasteAttributes.skipUntilCopy" => Explain::new(tl!("The next pastes use these same choices without showing this window, until you copy again.")),
        "pasteAttributes.ok" => {
            Explain::new(tl!("Gives the selected clips the ticked settings of the copied clip. Ticked effects and markers are added. Undo takes it back."))
        }
        "removeAttributes.ok" => Explain::new(tl!("Resets or deletes everything ticked above on the selected clips. Undo brings it back.")),
        "offlineFile.video" => Explain::new(tl!("The placeholder stands for a file that has picture.")),
        "offlineFile.audio" => Explain::new(tl!("The placeholder stands for a file that has sound.")),
        "offlineFile.width" | "offlineFile.height" => {
            Explain::new(tl!("Picture size in pixels of the placeholder for the missing file.")).needs(tl!("Tick the picture (video) box first."))
        }
        "timecode.reset" => Explain::new(tl!("When ticked, OK takes the time recorded in the file again, not the time typed above.")),
        "editMetadata.ok" => {
            Explain::new(tl!("Writes the fields you filled in to all selected clips and empties the ones ticked Clear. Other fields stay as they are."))
        }
        "updateMetadata.ok" => Explain::new(tl!(
            "Writes the details of the selected clips to small XMP text files next to their media. FilmCraft's older XMP files there are replaced. This cannot be undone."
        )),
        "makeSubclip.restrictTrims" | "editSubclip.restrictTrims" => {
            Explain::new(tl!("Stops the short clip from being made longer than the start and end you chose."))
        }
        "editSubclip.convertToMaster" => {
            Explain::new(tl!("Turns this short clip into a normal clip of the whole file, with the chosen part marked. No file on disk is changed."))
        }
        "frameHold.enabled" => Explain::new(tl!("Freezes the picture of the selected clips on one frame. Untick to remove the freeze.")),
        "frameHold.holdOn.in" => {
            Explain::new(tl!("Freezes on the first frame of the clip in the timeline (its In point).")).needs(tl!("Turn on Hold On first."))
        }
        "frameHold.holdOn.out" => {
            Explain::new(tl!("Freezes on the last frame of the clip in the timeline (its Out point).")).needs(tl!("Turn on Hold On first."))
        }
        "frameHold.holdOn.playhead" => Explain::new(tl!("Freezes on the frame at the current time in the timeline.")).needs(tl!("Turn on Hold On first.")),
        "frameHold.holdOn.sourceTimecode" => {
            Explain::new(tl!("Freezes on the frame with the time you type, counted by the file's own clock.")).needs(tl!("Turn on Hold On first."))
        }
        "frameHold.holdOn.sequenceTime" => {
            Explain::new(tl!("Freezes on the frame at the time you type, counted in the sequence.")).needs(tl!("Turn on Hold On first."))
        }
        "frameHold.holdFilters" => Explain::new(tl!("Keeps the effects still too, as they are on the frozen frame.")).needs(tl!("Turn on Hold On first.")),
        "fieldOptions.reverseFieldDominance" => {
            Explain::new(tl!("Not working yet: FilmCraft saves this choice, but the picture does not change. For old TV video made of half pictures (fields)."))
        }
        "fieldOptions.processing.none" => Explain::new(tl!("Leaves the half pictures (fields) of old TV video as they are.")),
        "fieldOptions.processing.alwaysDeinterlace" => {
            Explain::new(tl!("Not working yet: FilmCraft saves this choice, but the picture does not change. Meant to join half pictures into whole frames."))
        }
        "fieldOptions.processing.flickerRemoval" => {
            Explain::new(tl!("Not working yet: FilmCraft saves this choice, but the picture does not change. Meant to stop thin lines from flickering."))
        }
        "speedDuration.speed" => Explain::new(tl!("How fast the selected clips play. 100% is normal, 50% is half speed.")),
        "speedDuration.reverse" => Explain::new(tl!("Plays the selected clips backwards.")),
        "speedDuration.maintainPitch" => Explain::new(tl!("Keeps voices and music at their normal height when the speed changes.")),
        "speedDuration.ripple" => Explain::new(tl!("Moves the clips after this one earlier or later when its length changes.")),
        "speedDuration.interpolation.frameSampling" => Explain::new(tl!("At other speeds, repeats or skips frames.")),
        "speedDuration.interpolation.frameBlending" => Explain::new(tl!("At other speeds, mixes neighbor frames together for smoother motion.")),
        "speedDuration.interpolation.opticalFlow" => {
            Explain::new(tl!("At other speeds, creates new in-between frames from the movement. Smoothest, but slower."))
        }
        "linkMedia.match.fileName" | "linkMedia.fileName" => Explain::new(tl!("When ticked, a found file must have the same file name as the missing one.")),
        "linkMedia.match.extension" | "linkMedia.extension" => {
            Explain::new(tl!("When ticked, a found file must have the same file type ending as the missing one."))
        }
        "linkMedia.match.clipId" | "linkMedia.clipId" => {
            Explain::new(tl!("When ticked, a found file must have the same content code (clip ID) as the missing one. Renaming or moving a file keeps it."))
        }
        "linkMedia.match.duration" | "linkMedia.duration" => Explain::new(tl!("When ticked, a found file must have the same length as the missing one.")),
        "linkMedia.match.mediaStart" | "linkMedia.mediaStart" => {
            Explain::new(tl!("When ticked, a found file must have the same starting time as the missing one."))
        }
        "linkMedia.match.metadata" | "linkMedia.metadata" => {
            Explain::new(tl!("When ticked, a found file must have the same picture size, frame rate and number of sound channels."))
        }
        "linkMedia.alignTimecode" => Explain::new(tl!("Keeps each clip showing the same timecode (file clock time) as before in the new file.")),
        "linkMedia.relinkOthers" => Explain::new(tl!("After one file is found, also looks near it for the other missing files.")),
        "linkMedia.exactName" => Explain::new(tl!("Lists only files whose name is exactly the same. Unticked, it also lists files whose name contains it.")),
        "linkMedia.folder.browse" | "linkMedia.browse" => Explain::new(tl!("Lets you choose the folder to look in.")),
        "linkMedia.search" => Explain::new(tl!("Searches the chosen folder for the missing file.")),
        "linkMedia.link" => {
            Explain::new(tl!("Uses the picked file for this clip in the project. If the box for the other files is ticked, it links those too."))
                .needs(tl!("Search a folder and pick a file first."))
        }
        "linkMedia.locate" => Explain::new(tl!("Lets you pick the missing file yourself on your computer.")),
        "linkMedia.offline" => {
            Explain::new(tl!("Leaves this clip without its file and saves that with the project, so you are not asked again. It shows as missing (offline)."))
        }
        "linkMedia.offlineAll" => {
            Explain::new(tl!("Closes this window and leaves all these files missing. It is saved with the project, so you are not asked again."))
        }
        "linkMedia.reload" => Explain::new(tl!("Looks again for the files in the places where they were.")),
        "linkMedia.scriptMarks.ok" => {
            Explain::new(tl!("Links the clip to this file and keeps your script marks. If it is other footage, the marks point to the wrong moments."))
        }
        "linkMedia.scriptMarks.cancel" => Explain::new(tl!("Does not use this file. The clip and your script marks stay as they are.")),
        "makeOffline.deleteFiles.keep" => Explain::new(tl!("Only cuts the link to the files. They stay on your disk.")),
        "makeOffline.deleteFiles.delete" => {
            Explain::new(tl!("When you press OK, also deletes the media files from your disk. This cannot be undone. A file that another clip uses is kept."))
        }
        "makeOffline.ok" => {
            Explain::new(tl!("Cuts the link to the media files of the selected clips. If deleting is chosen above, the files also go from your disk for good."))
        }
        "replaceFromFolder.folder.browse" => Explain::new(tl!("Lets you choose the folder that holds the newer files.")),
        "replaceFromFolder.find" => {
            Explain::new(tl!("Looks in the folder for newer versions of the files of these clips and lists them. Nothing is replaced yet."))
        }
        "replaceFromFolder.ok" => Explain::new(tl!("Makes the ticked items use the newer files, everywhere in the project. The old files stay on your disk."))
            .needs(tl!("Tick a file that was found.")),
        "proxies.destination.browse" => Explain::new(tl!("Lets you choose the folder where the small editing copies (proxies) are saved.")),
        "pm.ok" => Explain::new(tl!("Writes the new copy of the project and its files to the chosen folder. Your open project does not change."))
            .needs(tl!("Tick a sequence and choose a folder.")),
        "projectDialog.addProperty" => Explain::new(tl!("Adds your own new column, named by the text in the search box. With an empty box it does nothing.")),
        "projectDialog.rename" => Explain::new(tl!("Gives the selected saved view preset a new name.")).needs(tl!("Select a saved preset first.")),
        "projectDialog.restore" => {
            Explain::new(tl!("Changes the Project panel to the view saved in the selected preset.")).needs(tl!("Select a saved preset first."))
        }
        "projectDialog.delete" => {
            Explain::new(tl!("Deletes the selected saved view preset. This cannot be undone.")).needs(tl!("Select a saved preset first."))
        }
        "projectDialog.overwrite" => Explain::new(tl!("Saves the view shown now (columns, sorting, sizes) over the selected preset. This cannot be undone.")),
        "saveArrangement.ok" => {
            Explain::new(tl!("Saves the places of the clips in this folder (bin). An arrangement with the same name is replaced. Undo brings it back."))
                .needs(tl!("Type a name first."))
        }
        "projectDialog.snap" => Explain::new(tl!("Cards line up on an invisible grid when you move them.")),
        "projectDialog.grid" => Explain::new(tl!("How far apart the lines of the invisible grid are that cards line up on. A bigger number leaves more room.")),
        "projectDialog.cardSize" => Explain::new(tl!("How big the cards of the clips are in Freeform view.")),
        "projectDialog.showNames" => {
            Explain::new(tl!("Not working yet: FilmCraft saves this choice, but the names always show on the cards in Freeform view."))
        }
        "projectDialog.showDurations" => Explain::new(tl!("Shows or hides how long each clip is, on its card in Freeform view.")),
        "projectSettings.videoDisplay" => Explain::new(tl!("Chooses how video times are written, for example as timecode or as a frame count.")),
        "projectSettings.audioDisplay" => Explain::new(tl!("Chooses how sound times are written: sound samples or milliseconds.")),
        "projectSettings.captureFormat" => Explain::new(tl!("Saves a video format name with the project. It changes nothing else yet.")),
        "projectSettings.titleSafe.horizontal" | "projectSettings.titleSafe.vertical" => {
            Explain::new(tl!("Size of the margin guide, in percent, that titles should stay inside."))
        }
        "projectSettings.actionSafe.horizontal" | "projectSettings.actionSafe.vertical" => {
            Explain::new(tl!("Size of the margin guide, in percent, that important action should stay inside."))
        }
        "projectSettings.ingest.enabled" => Explain::new(tl!("When on, files you import are also copied or converted as chosen below.")),
        "newProject.location.browse" => Explain::new(tl!("Lets you choose the folder for the new project.")).needs(tl!("Type the folder in the box instead.")),
        "newProject.create" => {
            Explain::new(tl!("Makes the new project in this folder and opens it. The open project closes; you are asked first if it has unsaved changes."))
        }
        "closeProject.save" | "quit.save" | "openProject.save" | "openDemoProject.save" | "newProject.save.save" => {
            Explain::new(tl!("Saves your changes to the project, then goes on."))
        }
        "closeProject.dontSave" | "quit.dontSave" | "openProject.dontSave" | "openDemoProject.dontSave" | "newProject.save.dontSave" => {
            Explain::new(tl!("Goes on without saving. The changes since your last save are lost and cannot be brought back."))
        }
        "revert.dontSave" => Explain::new(tl!("Throws away all changes since your last save and opens the saved file again. This cannot be undone.")),
        "sequenceSettings.timebase" => Explain::new(tl!("How many frames per second the sequence counts and plays.")),
        "sequenceSettings.videoDisplay" => Explain::new(tl!("Chooses how times in this sequence are written.")),
        "sequenceSettings.channelFormat" => Explain::new(tl!("The kind of final sound of the sequence: stereo, 5.1 surround or other.")),
        "sequenceSettings.sampleRate" => Explain::new(tl!("How many sound samples per second the sequence uses.")),
        "sequenceSettings.scaleMotion" => Explain::new(tl!("When the frame size changes, also changes clip positions and sizes to match.")),
        "sequenceSettings.maxRenderQuality" => Explain::new(tl!("Not working yet: FilmCraft saves this choice, but it does not change the picture.")),
        "sequenceSettings.maxBitDepth" => Explain::new(tl!("Would process colors with more precision. It is not available yet.")),
        "sequenceSettings.linearColor" => {
            Explain::new(tl!("FilmCraft always mixes colors in linear light, the way real light adds up. This cannot be turned off."))
        }
        "sequenceSettings.configurePreview" => Explain::new(tl!("Would set options of the preview file format. It is not available yet.")),
        "sequenceSettings.resetPreviewSize" => Explain::new(tl!("Would reset the preview picture size. A separate preview size is not available yet.")),
        "sequenceSettings.workingSpace" => {
            Explain::new(tl!("The color standard the whole sequence works in. Rec. 709 is normal video; the two Rec. 2100 ones are HDR (very bright)."))
        }
        "sequenceSettings.hlgSdr" => {
            Explain::new(tl!("Chooses how HLG (a kind of very bright HDR video) is turned into normal video: the way phones do it, or the way TV stations do."))
        }
        "sequenceSettings.tracks.video" => Explain::new(tl!("How many picture (video) tracks the new sequence starts with.")),
        "sequenceSettings.tracks.audio" => Explain::new(tl!("How many sound (audio) tracks the new sequence starts with.")),
        "sequenceSettings.wideGamut" => Explain::new(tl!("Works with a wider range of colors inside the sequence.")),
        "sequenceSettings.autoToneMap" => Explain::new(tl!("Fits very bright HDR and camera log footage into normal video colors automatically.")),
        "gfxTemplates.category" => Explain::new(tl!("Shows only the templates of one group.")),
        "gfxTemplates.install" => {
            Explain::new(tl!("Lets you choose a template file (.fcgt) and copies it to your list. A template file with the same name is replaced."))
        }
        "gfxTemplates.apply" => Explain::new(tl!("Puts the selected title or graphic template into the sequence.")).needs(tl!("Select a template first.")),
        "gfxTemplates.remove" => {
            Explain::new(tl!("Deletes the selected template file. This cannot be undone.")).needs(tl!("Select a template you installed; built-in ones stay."))
        }
        "replaceFonts.from" => Explain::new(tl!("Chooses the font in your project that you want to swap out.")),
        "backupCleanup.confirm" => Explain::new(tl!("Tick this to allow Clean Up to delete the old saved versions listed here.")),
        "backupCleanup.ok" => {
            Explain::new(tl!("Deletes the old saved versions listed above for good. This cannot be undone.")).needs(tl!("Tick the box above first."))
        }
        "script.rebind.confirm" => {
            Explain::new(tl!("Uses the new clip for every matching take (one filmed attempt) and removes their marks. Undo brings them back."))
        }
        "history.deleteRedoable.ok" => Explain::new(tl!("Deletes the dimmed steps, the ones you took back with Undo. After that you cannot redo them.")),
        "clipMismatch.ok" => Explain::new(tl!("Changes the sequence to the frame size and frame rate of this clip, then adds the clip. Undo takes both back.")),
        "clipMismatch.alternate" => Explain::new(tl!("Adds the clip and leaves the frame size and frame rate of the sequence as they are.")),
        "guides.save.ok" => {
            Explain::new(tl!("Saves the guide lines on the monitor under this name. A saved set with the same name is replaced without asking."))
        }
        "recovery.discard" => {
            Explain::new(tl!("Deletes the saved copy of this unsaved work right away. FilmCraft does not ask again, and it cannot be brought back."))
        }
        "recovery.later" => Explain::new(tl!("Closes this window and keeps the unsaved work. FilmCraft offers it again the next time it starts.")),
        "recovery.recover" => {
            Explain::new(tl!("Opens the saved copy in place of the project open now. Unsaved changes in that one are first kept as an auto-save version."))
        }
        "voiceover.discard" => Explain::new(tl!("Stops the recording, throws it away and closes this window. The recording cannot be brought back.")),
        "voiceover.source" => Explain::new(tl!("Chooses the microphone or other sound input your voice is recorded from.")),
        "voiceover.input" => Explain::new(tl!("Chooses which channel of that sound input is recorded.")),
        "voiceover.countdown" => Explain::new(tl!("Plays a short sound each second before the recording starts, so you know when to speak.")),
        "voiceover.preroll" => Explain::new(tl!("How many seconds the sequence plays before the recording starts.")),
        "voiceover.postroll" => Explain::new(tl!("How many seconds the sequence plays on after a recording that ends at the Out point.")),
        "markers.scope.Sequence" => Explain::new(tl!("Lists the markers of the sequence in the timeline.")),
        "markers.scope.Source" => Explain::new(tl!("Lists the markers of the clip open in the Source monitor.")),
        "markers.manageColors" => Explain::new(tl!("Opens a window to add, change or remove your own marker colors.")),
        "markers.selectAll" => Explain::new(tl!("Selects all markers that are listed now.")),
        "markers.deleteSelected" => Explain::new(tl!("Deletes the selected markers. Undo brings them back.")).needs(tl!("Select a marker in the list first.")),
        "markers.bulkColor" => Explain::new(tl!("Lets you pick one color for all selected markers.")).needs(tl!("Select a marker in the list first.")),
        "levelSpeech.ok" => {
            Explain::new(tl!("Sets the volume of the clips under Change. With the box above ticked, it replaces volume points. Undo takes it back."))
                .needs(tl!("Still measuring, or no clip would change."))
        }
        "levelSpeech.strength" => Explain::new(tl!("How much quiet and loud words inside each clip are brought closer together. 0 leaves them.")),
        "levelSpeech.replaceKeyframes" => Explain::new(tl!("Lets OK overwrite volume points over time (keyframes) that these clips already have.")),
        "plugins.search" => Explain::new(tl!("Type a word here: the list shows only the plug-ins that have it in their name, description or folder.")),
        "plugins.reload" => Explain::new(tl!("Reads the plug-in folder again, so new or changed plug-ins appear.")),
        "plugins.openFolder" => Explain::new(tl!("Opens the folder where plug-ins are kept, on your computer.")).needs(tl!("This needs a plug-in folder.")),
        "tts.new" => Explain::new(tl!("Starts a new spoken text, instead of changing the selected one.")),
        "tts.language" => Explain::new(tl!("Chooses the language the computer voice speaks.")),
        "tts.voice" => Explain::new(tl!("Chooses which computer voice reads your text.")),
        "tts.pitch" => Explain::new(tl!("Makes the voice higher or lower.")),
        "tts.pace" => Explain::new(tl!("How fast the voice speaks. 1 is normal.")),
        "tts.advanced" => Explain::new(tl!("Shows or hides the voice height and speed settings.")),
        "tts.addPause" => Explain::new(tl!("Adds a [pause 1s] mark at the end of the text. Change the number for a longer or shorter silence.")),
        "tts.hearVoice" => {
            Explain::new(tl!("Plays a short sample of the chosen voice.")).needs(tl!("Wait until the voice is ready, or download the natural voices."))
        }
        "tts.preview" => Explain::new(tl!("Reads your text aloud so you can check it. Nothing is added to the timeline."))
            .needs(tl!("Wait until the speech is made, or check the text and the voice.")),
        "tts.save" => Explain::new(tl!("Makes a sound clip of your text in the timeline, or updates the one you edit."))
            .needs(tl!("Wait until the speech is made, or check the sequence, the text and the voice.")),
        // also the text of the notice that asks and of the one that shows the running download
        "tts.download" => Explain::new(tl!("Downloads the natural voices once from the internet, but only after you say yes.")),
        "tts.download.cancel" => Explain::new(tl!("Stops the download of the natural voices.")),
        "tts.download.dismiss" => Explain::new(tl!("Closes this question. Nothing is downloaded.")),
        "tts.download.confirm" => Explain::new(tl!("Starts downloading the natural voices to this computer.")),
        "systemInfo.copy" => Explain::new(tl!("Copies the text about your computer, so you can paste it in a message.")),
        "exportFrame.path.browse" => Explain::new(tl!("Lets you choose the folder for the saved picture.")),
        "exportFrame.import" => Explain::new(tl!("Also adds the saved picture to your project.")),
        "exportFrame.replace.ok" => {
            Explain::new(tl!("Saves the picture over the file that has the same name. The old file is lost and cannot be brought back."))
        }
        "export.replace.ok" => Explain::new(tl!("Exports over the file that has the same name. The old file is lost and cannot be brought back.")),
        "presetManager.replace.ok" => Explain::new(tl!("Saves the current settings over the preset with this name. The old preset is lost.")),
        "exportFrame.depth.8" => Explain::new(tl!("Saves 8 bits per color, the normal choice with smaller files.")),
        "exportFrame.depth.16" => Explain::new(tl!("Saves 16 bits per color: finer colors, bigger file.")),
        "aafExport.audio.embedded" => Explain::new(tl!("Puts the sound inside the one exchange file.")),
        "aafExport.audio.separate" => Explain::new(tl!("Writes the sound as separate files next to the exchange file.")),
        "aafExport.audio.linked" => Explain::new(tl!("Does not copy the sound; the exchange file points to your original files.")),
        "aafExport.audioFormat.wav" => Explain::new(tl!("Writes the sound as WAV files.")).needs(tl!("Choose separate audio files first.")),
        "aafExport.audioFormat.aiff" => Explain::new(tl!("Writes the sound as AIFF files.")).needs(tl!("Choose separate audio files first.")),
        "aafExport.audioFormat.mxf" => {
            Explain::new(tl!("Writes the sound as MXF files, a format for professional systems.")).needs(tl!("Choose separate audio files first."))
        }
        "aafExport.trimAudio" => {
            Explain::new(tl!("Exports only the used parts of each sound file, not the whole file.")).needs(tl!("Choose embedded or separate audio first."))
        }
        "aafExport.handles" => {
            Explain::new(tl!("Extra frames kept before and after each used part, so it can be adjusted later.")).needs(tl!("Turn on Trim audio files first."))
        }
        "aafExport.renderAudioEffects" => {
            Explain::new(tl!("Bakes the sound effects of clips into the exported sound.")).needs(tl!("Choose embedded or separate audio first."))
        }
        "aafExport.breakoutToMono" => Explain::new(tl!("Splits stereo and surround sound into separate one-channel sounds.")),
        "aafExport.mixdownVideo" => Explain::new(tl!("Also renders the whole picture of the sequence into one video file.")),
        "omfExport.audio.embedded" => Explain::new(tl!("Puts the sound inside the one exchange file.")),
        "omfExport.audio.separate" => Explain::new(tl!("Writes the sound as separate files next to the exchange file.")),
        "omfExport.audioFormat.wav" => Explain::new(tl!("Writes the sound as WAV files.")).needs(tl!("Choose separate audio files first.")),
        "omfExport.audioFormat.aiff" => Explain::new(tl!("Writes the sound as AIFF files.")).needs(tl!("Choose separate audio files first.")),
        "omfExport.trimAudio" => {
            Explain::new(tl!("Exports only the used parts of each sound file, not the whole file.")).needs(tl!("Choose embedded or separate audio first."))
        }
        "omfExport.handles" => {
            Explain::new(tl!("Extra frames kept before and after each used part, so it can be adjusted later.")).needs(tl!("Turn on Trim audio files first."))
        }
        "omfExport.renderAudioEffects" => {
            Explain::new(tl!("Bakes the sound effects of clips into the exported sound.")).needs(tl!("Choose embedded or separate audio first."))
        }
        "omfExport.breakoutToMono" => Explain::new(tl!("Splits stereo and surround sound into separate one-channel sounds.")),
        k if like("projectSettings.scratch.*.browse", k) => Explain::new(tl!("Lets you choose the folder where FilmCraft keeps these working files.")),
        k if like("projectSettings.scratch.*.same", k) => Explain::new(tl!("Keeps these working files in the same place as the project file.")),
        k if like("removeAttributes.category.*", k) => Explain::new(tl!("Ticks or unticks everything in this group.")),
        k if like("pasteAttributes.category.*", k) => Explain::new(tl!("Ticks or unticks everything in this group.")),
        k if like("removeAttributes.effect.*", k) => Explain::new(tl!("When ticked, OK removes this effect from the selected clips. Undo brings it back.")),
        k if like("pasteAttributes.effect.*", k) => {
            Explain::new(tl!("When ticked, Paste adds this copied effect to the selected clips, after the effects they already have."))
        }
        k if like("replaceFromFolder.pair.*", k) => Explain::new(tl!("When ticked, OK makes this item use the newer file instead of its old one.")),
        k if like("audioChannels.clips.*.channel.*", k) => {
            Explain::new(tl!("When ticked, this one of the sound clips you get from the file plays this sound channel of the file."))
        }
        k if like("audioChannels.channel.*", k) => Explain::new(tl!("When ticked, the selected sound clips play this sound channel of their file.")),
        "audioChannels.count" => {
            Explain::new(tl!("How many sound clips you get when you put this file into a sequence. Below, choose which channels each one plays."))
        }
        k if like("audioChannels.format.*", k) => {
            Explain::new(tl!("Chooses the kind of sound clips made from the file: mono, stereo, 5.1 surround, or adaptive (any number of channels)."))
        }
        k if like("aafExport.sampleRate.*", k) => Explain::new(tl!("Sets the sound samples per second of the exported sound.")),
        k if like("omfExport.sampleRate.*", k) => Explain::new(tl!("Sets the sound samples per second of the exported sound.")),
        k if like("deleteTracks.*.target", k) => {
            Explain::new(tl!("Chooses which tracks OK deletes: all empty ones, or one track with everything on it.")).needs(tl!("Tick the box above first."))
        }
        k if like("aafExport.bitDepth.*", k) => Explain::new(tl!("Sets the bits per sound sample. More bits keep quiet sounds cleaner.")),
        k if like("omfExport.bitDepth.*", k) => Explain::new(tl!("Sets the bits per sound sample. More bits keep quiet sounds cleaner.")),
        k if like("editMetadata.clear*", k) => Explain::new(tl!("When you press Apply, empties this information field on all selected items.")),
        k if like("plugins.*.enabled", k) => Explain::new(tl!("Turns this plug-in (add-on) on or off.")),
        k if like("proxies.preset.*", k) => Explain::new(tl!("Chooses the size and format of the proxies, small copies of your videos for smooth editing.")),
        k if like("palette.remove.*", k) => {
            Explain::new(tl!("Removes this color from your saved custom colors. Clips and markers that use it keep their color."))
        }
        k if like("markers.filter.*", k) => Explain::new(tl!("Shows or hides the markers of this color. No marker is deleted.")),
        k if like("plugins.*.reset", k) => {
            Explain::new(tl!("Puts the settings of this plug-in back to their first values.")).needs(tl!("Turn this plug-in on first."))
        }
        k if like("plugins.broken.*", k) => Explain::new(tl!("Shows or hides why this plug-in (add-on) cannot be loaded.")),
        // the heading of a plug-in and its own controls: the ids of both may hold dots, so no key tells them apart
        k if like("plugins.*.*", k) => {
            Explain::new(tl!("Belongs to this plug-in (add-on). Click its name to show or hide its controls; its own text says what it does."))
                .needs(tl!("Turn this plug-in on first."))
        }
        // an id does not need a dot
        k if like("plugins.*", k) => Explain::new(tl!("Shows or hides the controls of this plug-in (add-on).")),
        k if like("palette.edit.*", k) => {
            Explain::new(tl!("Lets you change this saved color and its name. Clips and markers that already use it keep their color."))
        }
        _ => return None,
    })
}

/// Edit Marker and the color editors, and the windows that save a preset or a template, bring back an old save, show an
/// error, import from EffectCraft or export text.
fn windows(key: &str) -> Option<Explain> {
    Some(match key {
        "exportTemplate.ok" => Explain::new(tl!(
            "Saves this title as a template in your templates folder. A template file with the same name is replaced for good, without asking."
        )),
        k if like("exportTemplate.control.*.on", k) => {
            Explain::new(tl!("When ticked, this setting can be changed later in each title made from the template."))
        }
        "replaceFonts.ok" => Explain::new(tl!("Changes the font on the left to the one on the right everywhere in this project. Undo takes it back.")),
        "savePreset.ok" => Explain::new(tl!("Saves this effect and its settings as a preset. Your preset with the same name is replaced for good."))
            .needs(tl!("Type a name first.")),
        "savePreset.keyframes.scale" => {
            Explain::new(tl!("Spreads the keyframes (points that change a setting over time) to fit the length of the clip that gets the preset."))
        }
        "savePreset.keyframes.anchorIn" => {
            Explain::new(tl!("Keeps the keyframes (points that change a setting over time) at the same distance from the start of the clip."))
        }
        "savePreset.keyframes.anchorOut" => {
            Explain::new(tl!("Keeps the keyframes (points that change a setting over time) at the same distance from the end of the clip."))
        }
        "savePreset.keyframes.none" => Explain::new(tl!("Saves the settings as they are now, without keyframes (points that change a setting over time).")),
        "sequenceRecovery.save" => Explain::new(tl!("Chooses which earlier save of the project to look into. The newest is first.")),
        "sequenceRecovery.ok" => Explain::new(tl!("Shows the sequences inside the chosen save, so you can pick one. Nothing changes yet.")),
        "restoreCopy.sequence" => Explain::new(tl!("Chooses which sequence of that save to bring back.")),
        "restoreCopy.ok" => {
            Explain::new(tl!("Adds a copy of the chosen old sequence to the project. Your other sequences stay as they are. Save the project to keep it."))
        }
        "binLimits.ok" => Explain::new(tl!("Saves these limits. No backup is deleted until you run Preview Backup Cleanup.")),
        "binLimits.enabled" => Explain::new(tl!("Lets Preview Backup Cleanup delete old saves that are over the limits below.")),
        "binLimits.max_bin_backups" => Explain::new(tl!("How many old saves of all folders (bins) together a cleanup keeps.")),
        "binLimits.versions_per_bin" => Explain::new(tl!("How many old saves of each folder (bin) a cleanup keeps.")),
        "about.credits.names.username" => Explain::new(tl!("Lists the people by the name of their account.")),
        "about.credits.names.displayName" => Explain::new(tl!("Lists the people by the name they chose to show. Who chose none is listed by account name.")),
        "about.credits.names.realName" => Explain::new(tl!("Lists the people by their real name. Who gave none is listed by account name.")),
        "about.credits.sort" => Explain::new(tl!("Chooses the order of the people, for example by name, by date or by how much they changed.")),
        "about.credits.reverse" => Explain::new(tl!("Turns the order of the list around, so the last person comes first.")),
        "about.credits.grabBag" => Explain::new(tl!("Shows only the names, one after another.")),
        "about.credits.table" => Explain::new(tl!("Shows a table with a line for each person and the numbers of their work.")),
        "error.save" => Explain::new(tl!("Saves the project. This window stays open.")),
        "failedLink.copy" => Explain::new(tl!("Copies the web address, so you can paste it into your web browser.")),
        "error.dismiss" => Explain::new(tl!("Closes this message and goes on working. Save your project soon.")),
        "graphics.notice.reset" => Explain::new(tl!("Makes FilmCraft use the normal graphics mode again, from the next start of the app.")),
        "craftLinkImport.retry" => Explain::new(tl!("Reads the EffectCraft project again, so new or changed compositions show in the list.")),
        "craftLinkImport.ok" => Explain::new(tl!("Adds the ticked compositions to your project as clips linked to EffectCraft."))
            .needs(tl!("Wait until the project is read, then tick a composition.")),
        "monitorFullScreen.ok" => Explain::new(tl!("Moves this monitor into a window of its own that fills the chosen screen.")),
        k if like("monitorFullScreen.display.*", k) => Explain::new(tl!("Uses this screen for the full screen picture.")),
        "remixProperties.duration" => Explain::new(tl!("How long the music should be. FilmCraft cuts it to come close to this length.")),
        "remixProperties.segments" | "remixProperties.segments.field" => Explain::new(tl!("A higher number allows more cuts in the music, a lower one fewer.")),
        "remixProperties.variations" | "remixProperties.variations.field" => {
            Explain::new(tl!("How far a cut may move to find a place that sounds better. A higher number gives more freedom."))
        }
        "captionExport.format" => Explain::new(tl!("Chooses the kind of caption file to save.")),
        "captionExport.track" => Explain::new(tl!("Chooses which caption track is saved.")),
        "captionExport.everyFrame" => {
            Explain::new(tl!("Writes caption data for every frame, also where no caption shows. Some TV systems need it. For 29.97 frames per second only."))
        }
        "transcriptExport.format" => Explain::new(tl!("Chooses the kind of text document to save.")),
        "transcriptExport.timecodes" => Explain::new(tl!("Writes the time of each part next to its text.")),
        "transcriptExport.speakers" => Explain::new(tl!("Writes the name of the speaker before what is said.")),
        k if like("speechModel.license.*", k) => Explain::new(tl!("Opens the page with these license terms in your web browser.")),
        "speechModel.download" => Explain::new(tl!("Downloads the speech model from the internet to this computer, then writes out the speech.")),
        "markerProperties.apply" => Explain::new(tl!("Saves your changes to this marker and closes the window.")).needs(tl!("Type a valid time first.")),
        "markerProperties.delete" => Explain::new(tl!("Removes this marker and closes the window. Undo brings it back.")),
        "markerProperties.previous" => {
            Explain::new(tl!("Saves your changes, then opens the marker before this one.")).needs(tl!("There is no marker before it."))
        }
        "markerProperties.next" => Explain::new(tl!("Saves your changes, then opens the marker after this one.")).needs(tl!("There is no marker after it.")),
        "markerProperties.time" => Explain::new(tl!("The place of this marker, as a time. Type a new time to move the marker.")),
        "markerProperties.range" => Explain::new(tl!("When ticked, the marker covers a stretch of time, not only one moment.")),
        "markerProperties.duration" => {
            Explain::new(tl!("How long the stretch of time is that this marker covers.")).needs(tl!("Tick the box for a duration first."))
        }
        "markerProperties.kind.comment" => Explain::new(tl!("Makes this a normal marker with a note.")),
        "markerProperties.kind.chapter" => Explain::new(tl!("Marks the place where a chapter of the video starts.")),
        "markerProperties.kind.segmentation" => Explain::new(tl!("Marks the place where a new part of a program starts, for example after a break.")),
        "markerProperties.kind.webLink" => Explain::new(tl!("Gives this marker a web address, which you can type and open here.")),
        k if like("markerProperties.kind.*", k) => Explain::new(tl!("Chooses what kind of marker this is.")),
        k if like("markerProperties.preset.*", k) => Explain::new(tl!("Gives this marker this color.")),
        k if like("markerProperties.custom.*", k) => Explain::new(tl!("Gives this marker this color, one of the project's own colors.")),
        "markerProperties.addColor" => Explain::new(tl!("Opens a window to make a new color of your own for this marker.")),
        "markerProperties.openLink" => {
            Explain::new(tl!("Opens this web address in your web browser.")).needs(tl!("Type a full web address first, with https:// in front."))
        }
        "markerColor.add" => {
            Explain::new(tl!("Saves this color in the project's colors and picks it for the marker. Done in the marker window then keeps it."))
                .needs(tl!("Type a full color code first."))
        }
        "markerColor.native" | "labelColor.native" | "paletteColor.native" | "formColor.native" => {
            Explain::new(tl!("Opens the color window of your computer, so you can pick a color there."))
        }
        "labelColor.apply" => {
            Explain::new(tl!("Saves this color in the project's colors and gives it to the selected clips.")).needs(tl!("Type a full color code first."))
        }
        "palette.add" => Explain::new(tl!("Opens a color editor to add a new color to this list.")),
        "palette.save" => Explain::new(tl!("Saves this color and its name in the project's colors.")).needs(tl!("Type a full color code first.")),
        "palette.close" => Explain::new(tl!("Closes this window. The colors in the list are saved already.")),
        _ => return None,
    })
}

/// The layers of a title or graphic, in Properties and Essential Graphics.
fn graphics(key: &str) -> Option<Explain> {
    if let Some(id) = key.strip_prefix("graphics.prop.") {
        return match id.strip_suffix(".stopwatch") {
            Some(_) => Some(Explain::new(tl!(
                "Turns animation on or off. On saves a keyframe (a value at one moment). Off deletes all its keyframes; the value shown now stays."
            ))),
            None => layer_setting(id),
        };
    }
    Some(match key {
        "essentialGraphics.tab.browse" => Explain::new(tl!("Shows the ready titles and graphics (templates) you can add to the sequence.")),
        "essentialGraphics.tab.edit" => Explain::new(tl!("Shows the layers (parts) and settings of the selected title.")),
        "graphics.NewTextLayer" => Explain::new(tl!("Adds the words New Text to this title as a new layer. A layer is one part of a title.")),
        "graphics.NewRectangle" => Explain::new(tl!("Adds a rectangle to this title as a new layer. A layer is one part of a title.")),
        "graphics.NewEllipse" => Explain::new(tl!("Adds a circle to this title as a new layer. A layer is one part of a title.")),
        "graphics.deleteLayer" => Explain::new(tl!("Removes the selected layer (one part) from this title. Undo brings it back.")),
        "graphics.arrange.forward" => Explain::new(tl!("Moves the selected layer one step toward the front, over the layer that covered it.")),
        "graphics.arrange.backward" => Explain::new(tl!("Moves the selected layer one step toward the back, behind the next layer.")),
        "graphics.align.left" => Explain::new(tl!("Moves the selected layer to the left edge of the picture.")),
        "graphics.align.hcenter" => Explain::new(tl!("Moves the selected layer to the middle of the picture, between left and right.")),
        "graphics.align.right" => Explain::new(tl!("Moves the selected layer to the right edge of the picture.")),
        "graphics.align.top" => Explain::new(tl!("Moves the selected layer to the top edge of the picture.")),
        "graphics.align.vcenter" => Explain::new(tl!("Moves the selected layer to the middle of the picture, between top and bottom.")),
        "graphics.align.bottom" => Explain::new(tl!("Moves the selected layer to the bottom edge of the picture.")),
        "graphics.distribute.horizontal" => {
            Explain::new(tl!("Puts the same distance from left to right between all layers. It needs three or more; the outer two stay."))
        }
        "graphics.distribute.vertical" => {
            Explain::new(tl!("Puts the same distance from top to bottom between all layers. It needs three or more; the outer two stay."))
        }
        "graphics.textProperties" => Explain::new(tl!("Opens a window to choose how the text breaks into lines and how letter pairs are drawn.")),
        "graphics.textProperties.type.point" => Explain::new(tl!("The text starts a new line only where you press Enter.")),
        "graphics.textProperties.type" => {
            Explain::new(tl!("Chooses how lines break: only where you press Enter (point), or also by themselves at the edge of the box (paragraph)."))
        }
        "graphics.textProperties.type.paragraph" => {
            Explain::new(tl!("Paragraph text goes on to a new line by itself at the edge of its box.")).needs(tl!("Not for vertical text."))
        }
        "graphics.textProperties.ligatures" => Explain::new(tl!("Joins some letter pairs, such as f and i, into one shape.")),
        "graphics.pin.to" => {
            Explain::new(tl!("Chooses what this layer follows: nothing, the video frame or another layer. The buttons below choose the edges."))
        }
        "graphics.pin.left" => {
            Explain::new(tl!("Keeps the left edge of this layer at the same distance from what it is pinned to. With no edge on, the pin is removed."))
        }
        "graphics.pin.top" => {
            Explain::new(tl!("Keeps the top edge of this layer at the same distance from what it is pinned to. With no edge on, the pin is removed."))
        }
        "graphics.pin.right" => {
            Explain::new(tl!("Keeps the right edge of this layer at the same distance from what it is pinned to. With no edge on, the pin is removed."))
        }
        "graphics.pin.bottom" => {
            Explain::new(tl!("Keeps the bottom edge of this layer at the same distance from what it is pinned to. With no edge on, the pin is removed."))
        }
        "graphics.roll.mode" => Explain::new(tl!("Makes the title move by itself: Roll goes up like film credits, Crawl goes sideways, Off stays still.")),
        "graphics.roll.startOffScreen" => Explain::new(tl!("The title starts just outside the picture and moves in.")),
        "graphics.roll.endOffScreen" => Explain::new(tl!("The title moves on until it has left the picture, instead of stopping at the edge.")),
        "graphics.roll.preroll" => Explain::new(tl!("How many frames the title stands still before it starts to move.")),
        "graphics.roll.easeIn" => Explain::new(tl!("How many frames the title takes to reach full speed.")),
        "graphics.roll.easeOut" => Explain::new(tl!("How many frames the title takes to slow down to a stop.")),
        "graphics.roll.postroll" => Explain::new(tl!("How many frames the title stands still after it has stopped moving.")),
        "graphics.time.intro" => Explain::new(tl!("How many frames at the start keep their animation speed when you make the clip longer or shorter.")),
        "graphics.time.outro" => Explain::new(tl!("How many frames at the end keep their animation speed when you make the clip longer or shorter.")),
        k if like("graphics.section.*", k) => Explain::new(tl!("Shows or hides this group of settings.")),
        k if like("graphics.layers.*.visible", k) => Explain::new(tl!("Shows or hides this layer (one part of the title). It is not deleted.")),
        k if like("graphics.layers.*", k) => Explain::new(tl!("Selects this layer (one part of the title), so the settings below change it.")),
        k if like("gfxTemplates.control.*", k) => Explain::new(tl!("Changes this part of the template, only in the selected title.")),
        _ => return None,
    })
}

/// A setting of one layer of a title: `id` is the parameter, a point's with its `.x` or `.y`.
pub(super) fn layer_setting(id: &str) -> Option<Explain> {
    Some(Explain::new(match id {
        "position.x" => tl!("Moves this layer left or right."),
        "position.y" => tl!("Moves this layer up or down."),
        "anchor.x" => tl!("Moves left or right the point that this layer turns and grows around."),
        "anchor.y" => tl!("Moves up or down the point that this layer turns and grows around."),
        "scale" => tl!("Makes this layer bigger or smaller, in percent."),
        "scale_width" => tl!("Makes only the width of this layer bigger or smaller."),
        "uniform_scale" => tl!("On: width and height change size together. Off: you can change each one alone."),
        "rotation" => tl!("Turns this layer, in degrees."),
        "opacity" => tl!("Sets how solid this layer is. At 0% you cannot see it."),
        "font" => tl!("Chooses the shapes of the letters."),
        "font_style" => tl!("Chooses a form of this font, for example regular, bold or italic."),
        "size" => tl!("Makes the letters bigger or smaller."),
        "size.x" => tl!("Sets how wide this shape is, in pixels."),
        "size.y" => tl!("Sets how high this shape is, in pixels."),
        "align" => tl!("Chooses where the lines of the text line up: left, middle, right, or both sides."),
        "align.0" => tl!("Lines up the start of all text lines at the left."),
        "align.1" => tl!("Puts all text lines in the middle."),
        "align.2" => tl!("Lines up the end of all text lines at the right."),
        "align.3" => tl!("Stretches the text lines so that both sides are straight."),
        "tracking" => tl!("Changes the space between all letters. Below 0 they come closer together."),
        "leading" => tl!("Changes the space between the lines of text."),
        "baseline_shift" => tl!("Moves the letters up or down from their line."),
        "vertical" => tl!("Writes the text from top to bottom instead of from side to side."),
        "box_width" => tl!("How wide the text can be before it goes on to a new line. 0 means no limit."),
        "box_height" => tl!("How high the box of the text is, in pixels."),
        "faux_bold" => tl!("Makes the letters thicker, also when the font has no bold form."),
        "faux_italic" => tl!("Leans the letters to the right, also when the font has no italic form."),
        "caps" => tl!("Chooses normal letters, all big letters, or small letters drawn as small capitals."),
        "all_caps" => tl!("Shows all letters as big letters. The text you typed does not change."),
        "small_caps" => tl!("Shows small letters as smaller capitals. The text you typed does not change."),
        "underline" => tl!("Draws a line under the text."),
        "strikethrough" => tl!("Draws a line through the middle of the text."),
        "kerning" => tl!("Uses the spacing the font has for letter pairs such as A and V."),
        "ligatures" => tl!("Joins some letter pairs, such as f and i, into one shape."),
        "shape" => tl!("Chooses the form of this shape, for example a rectangle or an ellipse."),
        "corner_radius" => tl!("Makes the corners of the rectangle rounder."),
        "sides" => tl!("How many sides the polygon has."),
        "fill" => tl!("Turns the color inside the letters or shape on or off."),
        "fill_color" => tl!("Chooses the color inside the letters or shape."),
        "fill_kind" => tl!("Chooses one color, or a gradient: a slow change from one color to another."),
        "gradient_start" => tl!("Chooses the color the gradient (slow color change) starts with."),
        "gradient_end" => tl!("Chooses the color the gradient (slow color change) ends with."),
        "gradient_angle" => tl!("Turns the direction in which the colors change. 0 goes from left to right."),
        "gradient_offset" => tl!("Moves the place where one color changes into the other."),
        "stroke" | "stroke2" => tl!("Turns this line around the letters or shape on or off."),
        "stroke_color" | "stroke2_color" => tl!("Chooses the color of the line around the letters or shape."),
        "stroke_width" | "stroke2_width" => tl!("Sets how thick the line around the letters or shape is."),
        "stroke_type" | "stroke2_type" => tl!("Chooses whether the line is drawn outside, on or inside the edge."),
        "background" => tl!("Turns the colored box behind this layer on or off."),
        "background_color" => tl!("Chooses the color of the box behind this layer."),
        "background_opacity" => tl!("Sets how solid the box behind this layer is. At 0% you cannot see it."),
        "background_size" => tl!("Sets how far the box reaches past the letters or shape."),
        "background_radius" => tl!("Makes the corners of the box rounder."),
        "shadow" => tl!("Turns the shadow of the letters or shape on or off."),
        "shadow_color" => tl!("Chooses the color of the shadow."),
        "shadow_opacity" => tl!("Sets how solid the shadow is. At 0% you cannot see it."),
        "shadow_angle" => tl!("Sets the direction in which the shadow falls."),
        "shadow_distance" => tl!("Sets how far the shadow is from the letters or shape."),
        "shadow_size" => tl!("Makes the shadow bigger than the letters or shape."),
        "shadow_blur" => tl!("Makes the edge of the shadow softer."),
        _ => {
            // the parts of a color control, such as its picker, belong to the setting itself
            let (setting, _) = id.split_once('.').filter(|(_, part)| !matches!(*part, "x" | "y"))?;
            return layer_setting(setting);
        }
    }))
}

/// The Export page, quick export and the preset window.
fn export(key: &str) -> Option<Explain> {
    let found = export_button(key)?;
    // a running export greys all settings out; the list and the preview have reasons of their own
    let is_setting = !["export.queue.", "export.preview.", "presetManager."].iter().any(|start| key.starts_with(start));
    Some(if found.needs.is_none() && is_setting { found.needs(tl!("Wait until the export is done.")) } else { found })
}

fn export_button(key: &str) -> Option<Explain> {
    Some(match key {
        "export.destination.mediaFile" => Explain::new(tl!("Shows the settings for saving your video as a file on this computer.")),
        "export.preset" => Explain::new(tl!("Chooses a ready set of export settings. It replaces the settings below.")),
        "export.preset.more" => Explain::new(tl!("Opens the preset window, where you save, load or delete export settings.")),
        "export.format" => Explain::new(tl!("Chooses the kind of file to make, for example video, sound only or pictures.")),
        "export.location" | "export.location.browse" => Explain::new(tl!("Lets you choose the folder where the exported file is saved.")),
        "export.versionNumber" => Explain::new(tl!("Adds a number to the file name, so an older export is not replaced."))
            .needs(tl!("Not for picture sequences, or while an export runs.")),
        "export.video.matchSize" => Explain::new(tl!("Uses the frame size of your sequence for the file.")),
        "export.video.matchRate" => Explain::new(tl!("Uses the frames per second of your sequence for the file.")),
        "export.video.alpha" => Explain::new(tl!("Also saves which parts of the picture are see-through, if the format can.")),
        "export.video.intraOnly" => Explain::new(tl!("Stores every frame whole. The file is bigger but easier to edit later.")),
        "export.video.level" => Explain::new(tl!("A limit of the video format that some players require. Leave it on automatic if unsure.")),
        "export.video.profile" => Explain::new(tl!("Chooses a variant of the video format. Higher ones look better but play on fewer devices.")),
        "export.video.bitrateMode" => Explain::new(tl!("Chooses how the data rate is set: constant, or changing with the picture.")),
        "export.video.fixedBitrate" => Explain::new(tl!("Changes from a rate that follows the frame size to one you type yourself.")),
        "export.video.keyframeOn" => {
            Explain::new(tl!("Lets you set how often a whole frame is stored.")).needs(tl!("Turn All Intra off, or wait for the export."))
        }
        "export.versionNumber.number" => {
            Explain::new(tl!("The number added to the file name. It is the next free one until you type another; empty the field to go back."))
        }
        "export.multiplexer" => Explain::new(tl!("Chooses the kind of file that holds the picture and sound, for example MP4 or QuickTime.")),
        "export.video.aspect" => Explain::new(tl!("Chooses the shape of each pixel (picture dot) in the exported file. Square is usual.")),
        "export.video.fieldOrder" => Explain::new(tl!("How each frame is drawn in the file. Only Progressive, the whole picture at once, can be chosen now.")),
        "export.video.width" => Explain::new(tl!("How wide the exported picture is, in pixels (picture dots).")),
        "export.video.height" => Explain::new(tl!("How high the exported picture is, in pixels (picture dots).")),
        "export.video.fps" => Explain::new(tl!("How many frames per second the exported file has.")),
        "export.video.mxfCodec" => Explain::new(tl!("Chooses how the picture is stored inside the MXF file.")),
        "export.video.proresProfile" | "export.video.dnxProfile" => Explain::new(tl!("Chooses the picture quality. Better ones make bigger files.")),
        "export.video.apvProfile" => {
            Explain::new(tl!("Chooses how much color detail is kept. 444 keeps more than 422, and 12 more than 10. More makes a bigger file."))
        }
        "export.video.uncompressedPixelFormat" => Explain::new(tl!("Chooses how the color of each pixel (picture dot) is stored in the file.")),
        "export.video.exrCompression" => Explain::new(tl!("Chooses how the picture files are made smaller. The picture stays exactly the same.")),
        "export.video.crf" => Explain::new(tl!("The picture quality. A lower number looks better and makes a bigger file.")),
        "export.video.qp" => Explain::new(tl!("How strongly every frame is compressed. A lower number looks better and makes a bigger file.")),
        "export.video.target" => Explain::new(tl!("The data used for each second of video. More looks better and makes a bigger file.")),
        "export.video.max" => Explain::new(tl!("The most data a difficult part of the video may use for each second.")),
        "export.video.keyframe" => Explain::new(tl!("At most this many frames pass before a whole frame is stored again. Fewer make a bigger file."))
            .needs(tl!("Turn All Intra off, or wait for the export.")),
        "export.video.lookaheadFrames" => Explain::new(tl!("How many coming frames the encoder looks at before it stores one.")),
        "export.video.quality" => Explain::new(tl!("The picture quality, from 1 to 100. A higher number looks better and makes a bigger file.")),
        "export.audio.bits" => Explain::new(tl!("Chooses how exactly the sound is stored. More bits are more exact and make a bigger file.")),
        "export.audio.flacLevel" => Explain::new(tl!("0 is the fastest, 8 makes the smallest file. The sound stays exactly the same.")),
        "export.effects.videoLimiter.min" => Explain::new(tl!("The darkest level allowed in the exported picture, in percent of full brightness.")),
        "export.effects.videoLimiter.max" => Explain::new(tl!("The brightest level allowed in the exported picture, in percent of full brightness.")),
        "export.effects.loudness.target" => {
            Explain::new(tl!("How loud the whole export should be, in LUFS (a unit of how loud it seems). A higher number is louder."))
        }
        "export.effects.loudness.truePeak" => {
            Explain::new(tl!("The highest level a loud moment may reach. A lower number leaves more room before it distorts."))
        }
        "export.range.start" => Explain::new(tl!("Where your own range starts, in seconds from the start of the sequence.")),
        "export.range.end" => Explain::new(tl!("Where your own range ends, in seconds from the start of the sequence.")),
        "export.video.multipass" => Explain::new(tl!("Looks at the video more than once to use the data better. Slower.")),
        "export.video.spatialAq" => Explain::new(tl!("Gives more data to flat areas of the picture, where faults show easily.")),
        "export.video.lookaheadOn" => Explain::new(tl!("Lets the encoder look at coming frames to use the data better.")),
        "export.video.hardwareEncoding" => Explain::new(tl!("Uses the video chip of your computer to export faster.")),
        "export.video.maxDepth" => {
            Explain::new(tl!("Changes nothing: FilmCraft always works with the most color precision. The choice is only kept in your presets."))
        }
        "export.video.maxQuality" => Explain::new(tl!("Resizes the picture more carefully. It looks better but is slower.")),
        "export.gpuRendering" => Explain::new(tl!("Uses the graphics card to draw the pictures during export.")),
        "export.audio.include" => Explain::new(tl!("Puts the sound of the sequence in the exported file.")),
        "export.audio.codec" => Explain::new(tl!("Chooses how the sound is stored in the file.")),
        "export.audio.sampleRate" => Explain::new(tl!("Sets the sound samples per second in the exported file.")),
        "export.audio.channels" => Explain::new(tl!("Chooses mono, stereo or surround sound for the file.")),
        "export.audio.bitrate" => Explain::new(tl!("Data used for each second of sound. Higher sounds better and makes a bigger file.")),
        "export.effects.imageOverlay" => Explain::new(tl!("Draws a picture, such as your logo, over the exported video.")),
        "export.effects.imageOverlay.browse" => Explain::new(tl!("Lets you choose the picture file to draw over the video.")),
        "export.effects.nameOverlay" => Explain::new(tl!("Writes a name text over the exported video.")),
        "export.effects.timecodeOverlay" => Explain::new(tl!("Writes the running time over the exported video.")),
        "export.effects.videoLimiter" => Explain::new(tl!("Holds the brightness of the exported picture inside set limits.")),
        "export.effects.loudness" => Explain::new(tl!("Changes the volume of the whole export to a standard loudness.")),
        "export.captions.burn" => Explain::new(tl!("Draws the captions into the picture so they always show. It turns the separate caption file off.")),
        "export.captions.mode" => Explain::new(tl!("Chooses whether captions are left out, saved as a separate file or drawn into the picture.")),
        "export.captions.format" => Explain::new(tl!("Chooses the kind of caption file.")),
        "export.preview.first" => Explain::new(tl!("Jumps the export preview to the In point, the start of the exported part.")),
        "export.preview.stepBack" => Explain::new(tl!("Moves the export preview back one frame.")),
        "export.preview.toggle" => Explain::new(tl!("Plays or pauses the export preview.")),
        "export.preview.stepForward" => Explain::new(tl!("Moves the export preview forward one frame.")),
        "export.preview.last" => Explain::new(tl!("Jumps the export preview to the end of the exported part.")),
        "export.preview.scrub" => Explain::new(tl!("Drag to move through the part you are exporting.")),
        "export.range" => Explain::new(tl!("Chooses which part is exported: the whole sequence, the marked part or your own range.")),
        "export.scaling" => Explain::new(tl!("Chooses what happens when the picture shape differs: fit with bars, fill or stretch.")),
        "export.sendToQueue" => Explain::new(tl!("Adds this export to the waiting list. If the list is already running, it starts by itself."))
            .needs(tl!("Wait until the export is done, or correct the range.")),
        "export.button" => Explain::new(tl!("Saves the file now. Asks before it replaces one with the same name. While it runs, click again to cancel."))
            .needs(tl!("Wait for the list to finish, or correct the range.")),
        "export.queue.start" => Explain::new(tl!("Starts the waiting exports, one after another. Asks before it replaces a file."))
            .needs(tl!("Add an export to the list first, or wait for the running ones.")),
        "export.queue.stop" => Explain::new(tl!("Stops starting new exports. The one running now still finishes.")).needs(tl!("The list is not running now.")),
        "export.queue.clear" => {
            Explain::new(tl!("Removes finished, failed and cancelled jobs from the list. Your files stay.")).needs(tl!("Nothing in the list has ended yet."))
        }
        "quickExport.location" => Explain::new(tl!("Lets you choose the folder and name for the file.")),
        "quickExport.versionNumber" => Explain::new(tl!("Adds a number to the file name, so an older export is not replaced."))
            .needs(tl!("Not for picture sequences, or while an export runs.")),
        "quickExport.go" => Explain::new(tl!("Exports the sequence now with the chosen settings. Asks before it replaces a file with the same name.")),
        "presetManager.favoritesOnly" => Explain::new(tl!("Lists only the presets you marked with a star.")),
        "presetManager.import" => Explain::new(tl!("Loads export presets from a file on your computer. Your own presets with the same names are replaced.")),
        "presetManager.export" => Explain::new(tl!("Saves the selected preset to a file, to share or keep.")).needs(tl!("Select a preset first.")),
        "presetManager.delete" => {
            Explain::new(tl!("Deletes the selected preset of your own. This cannot be undone.")).needs(tl!("Select one of your own presets."))
        }
        "presetManager.ok" => Explain::new(tl!("Uses the selected preset. It replaces the export settings you have now.")).needs(tl!("Select a preset first.")),
        k if like("presetManager.item.*.mark", k) => {
            Explain::new(tl!("Puts this preset in the Favorites group at the top of the Preset menu, or takes it out. The preset itself does not change."))
        }
        "presetManager.save" => Explain::new(tl!("Saves the current export settings as a preset. Asks before it replaces your own preset with the same name."))
            .needs(tl!("Type a name first.")),
        k if like("export.queue.item.*.up", k) => {
            Explain::new(tl!("Moves this export one place earlier in the list.")).needs(tl!("It is first already, or it is running."))
        }
        k if like("export.queue.item.*.down", k) => Explain::new(tl!("Moves this export one place later in the list.")).needs(tl!("It is last already.")),
        k if like("export.queue.item.*.cancel", k) => Explain::new(tl!("Cancels this export.")),
        k if like("export.queue.item.*.remove", k) => {
            Explain::new(tl!("Takes this job off the list. Files already saved stay.")).needs(tl!("Cancel it first, or wait until it has finished."))
        }
        k if like("export.effects.*.size", k) => Explain::new(tl!("How big this is drawn, in percent of the picture.")),
        k if like("export.effects.*.opacity", k) => Explain::new(tl!("How solid this is drawn. At 0% you cannot see it.")),
        k if like("export.effects.*.position", k) => Explain::new(tl!("Chooses the place in the picture where this is drawn.")),
        k if like("export.queue.item.*.retry", k) => {
            Explain::new(tl!("Puts this export back in the list and starts the list, so other waiting exports run too. A finished file may be replaced."))
        }
        k if like("quickExport.preset.*", k) => Explain::new(tl!("Chooses this ready set of settings for the export.")),
        k if like("export.section.*", k) => Explain::new(tl!("Shows or hides this group of export settings.")),
        _ => return None,
    })
}

/// The Text panel: transcript, captions and graphics.
fn text(key: &str) -> Option<Explain> {
    Some(match key {
        "text.transcript.generate" => {
            Explain::new(tl!("Writes out the speech of the clips selected in the Project panel, or else of the sequence. Replaces their old transcript."))
                .needs(tl!("This version has no speech-to-text."))
        }
        "text.transcribing.cancel" => Explain::new(tl!("Stops writing out the speech.")).needs(tl!("It is stopping already.")),
        "text.transcript.extract" => Explain::new(tl!("Cuts the selected words out of the sequence and closes the gap.")).needs(tl!("Select words first.")),
        "text.transcript.lift" => Explain::new(tl!("Removes the selected words from the sequence and leaves an empty gap.")).needs(tl!("Select words first.")),
        "text.transcript.removeFillers" => Explain::new(tl!("Cuts filler words such as um and uh out of the sequence and closes the gaps.")),
        "text.transcript.removePauses" => Explain::new(tl!("Shortens silences of 1 second or more to a very short pause and closes the gaps.")),
        "text.transcript.createCaptions" => {
            Explain::new(tl!("Adds a new caption track to the sequence and fills it with captions made from the written out words."))
        }
        "text.transcript.export" => Explain::new(tl!("Saves the written out words as a text document.")),
        "text.captions.newTrack" => Explain::new(tl!("Adds a new, empty caption track (a row for subtitles) to the sequence.")),
        "text.captions.import" => Explain::new(tl!("Lets you choose a caption file and adds its captions to the sequence.")),
        "text.captions.track" => Explain::new(tl!("Chooses which caption track is listed, or adds a new one.")),
        "text.captions.add" => Explain::new(tl!("Adds a new caption at the current time.")).needs(tl!("Move to a time with no caption.")),
        "text.captions.split" => {
            Explain::new(tl!("Cuts the caption at the current time into two captions.")).needs(tl!("Move the current time inside a caption."))
        }
        "text.captions.merge" => Explain::new(tl!("Joins the selected captions into one.")).needs(tl!("Select two or more captions.")),
        "text.captions.delete" => Explain::new(tl!("Deletes the selected captions. Undo brings them back.")).needs(tl!("Select a caption first.")),
        "text.captions.export" => Explain::new(tl!("Saves the captions of this track to a file.")).needs(tl!("The track needs a caption.")),
        "text.captions.style.menu" => Explain::new(tl!("Opens ways to copy, paste, save and reuse the look of the captions.")),
        "text.captions.style.preset.ok" => {
            Explain::new(tl!("Saves this look as a caption preset. Your own preset with the same name is replaced for good, without asking."))
        }
        "text.captions.style.background" => Explain::new(tl!("Draws a colored box behind the caption text.")),
        "text.captions.style.outline" => Explain::new(tl!("Draws a line around each letter of the captions.")),
        "text.captions.style.color" => Explain::new(tl!("Chooses the text color of all captions on this track.")),
        "text.captions.style.font" => Explain::new(tl!("Chooses the font (letter shapes) of all captions on this track.")),
        "text.captions.style.fontStyle" => Explain::new(tl!("Chooses how the letters look on this track, for example regular, bold or italic.")),
        "text.captions.style.size" => Explain::new(tl!("How big the letters of all captions on this track are, in pixels.")),
        "text.captions.style.outlineWidth" => Explain::new(tl!("How thick the line around the letters is, in pixels.")).needs(tl!("Turn on Outline first.")),
        "text.captions.style.align.left" => Explain::new(tl!("Starts the lines of all captions on this track at the left.")),
        "text.captions.style.align.center" => Explain::new(tl!("Puts the lines of all captions on this track in the middle.")),
        "text.captions.style.align.right" => Explain::new(tl!("Ends the lines of all captions on this track at the right.")),
        "text.captions.style.anchor.top" => Explain::new(tl!("Shows the captions of this track at the top of the picture.")),
        "text.captions.style.anchor.middle" => Explain::new(tl!("Shows the captions of this track halfway down the picture.")),
        "text.captions.style.anchor.bottom" => Explain::new(tl!("Shows the captions of this track at the bottom of the picture.")),
        "text.captions.style.outlineColor" => Explain::new(tl!("Chooses the color of the line around the letters.")).needs(tl!("Turn on Outline first.")),
        "speechModel.cancel" => Explain::new(tl!("Closes this without making a transcript. A download that is running stops.")),
        k if k == "properties.caption.in" || like("text.captions.*.in", k) => Explain::new(tl!("The time this caption appears. Type a new time to change it.")),
        k if k == "properties.caption.out" || like("text.captions.*.out", k) => {
            Explain::new(tl!("The time this caption goes away. Type a new time to change it."))
        }
        k if like("text.captions.*.goto", k) => Explain::new(tl!("Selects this caption and moves to its time.")),
        k if like("text.graphics.*.goto", k) => Explain::new(tl!("Selects this title and moves to its time.")),
        k if like("text.search.result.*", k) => Explain::new(tl!("Opens the clip where these words are spoken in the Source monitor, at that moment.")),
        k if like("text.tab.*", k) => Explain::new(tl!("Shows this part of the Text panel: transcript, captions, graphics or search.")),
        _ => return None,
    })
}

/// The Script panel.
fn script(key: &str) -> Option<Explain> {
    Some(match key {
        "script.document" => Explain::new(tl!("Chooses which script is shown.")),
        "script.new" => Explain::new(tl!("Makes a new, empty script in the project.")),
        "script.import" => Explain::new(tl!("Lets you choose a plain text file and makes a new script from it.")),
        "script.scene.add" => {
            Explain::new(tl!("Lets you type or change the scene number of the selected line of the script.")).needs(tl!("Select a line first."))
        }
        "script.page.add" => {
            Explain::new(tl!("Lets you type or change the page number of the selected line of the script.")).needs(tl!("Select a line first."))
        }
        "script.scene.combo" | "script.page.combo" => Explain::new(tl!("Jumps to the line with the chosen scene or page number.")),
        "script.mark.add" => Explain::new(tl!("Ties the selected line to the current time of the Source monitor, inside the selected take."))
            .needs(tl!("Select a line of a take that has its video; no other take may play.")),
        "script.offscreen.toggle" => {
            Explain::new(tl!("Marks the selected lines of the take as spoken off camera, or removes that mark.")).needs(tl!("Select lines of a take first."))
        }
        "script.playTake" => Explain::new(tl!("Plays the selected take (one filmed attempt) in the Source monitor. Click again to stop."))
            .needs(tl!("Select a take that has its video.")),
        "script.recordMarks" => Explain::new(tl!("Plays the take; click its lines as they are spoken to set their times. Click again to stop."))
            .needs(tl!("Select a take that has its video.")),
        "script.settings" => Explain::new(tl!("Shows or hides settings for how the script looks.")),
        "script.search.previous" => {
            Explain::new(tl!("Goes back to the last line before this one that has your search text.")).needs(tl!("No line has this text."))
        }
        "script.search.next" => Explain::new(tl!("Goes on to the next line that has your search text.")).needs(tl!("No line has this text.")),
        "script.findSource" => Explain::new(tl!("This clip is used in more than one take. Choose one to open its script there.")),
        "script.settings.textSize" => Explain::new(tl!("How big the text of the script is.")),
        "script.settings.rowSpacing" => Explain::new(tl!("How much empty space is between the lines of the script.")),
        "script.settings.thumbnailSize" => Explain::new(tl!("How wide the small setup pictures are.")),
        "script.settings.candleWidth" => Explain::new(tl!("How wide the column of each take (one filmed attempt) is beside the script.")),
        "script.settings.candleDistance" => Explain::new(tl!("How much space is between the columns of two takes (filmed attempts).")),
        "script.settings.preroll" => Explain::new(tl!("How many seconds before a mark the Source monitor starts when you jump to it.")),
        "script.settings.lineNumbers" => Explain::new(tl!("Shows or hides the number of each line of the script.")),
        "script.settings.leftMargin" => Explain::new(tl!("How much space is left of the script text, in pixels.")),
        "script.settings.wrapMargin" => Explain::new(tl!("How wide the script text can be, in pixels, before it goes on to a new line.")),
        "script.settings.keepThumbnailsVisible" => Explain::new(tl!("Keeps the small setup pictures on screen while you scroll the script.")),
        "script.settings.rowColors" => Explain::new(tl!("Colors the script rows to make them easier to follow.")),
        "script.settings.showPageControls" => Explain::new(tl!("Shows the Pg: list in the toolbar, used to jump to a page number.")),
        "script.settings.hidePageNumbers" => Explain::new(tl!("Hides the page numbers at the right side of the script.")),
        "script.color.apply" => Explain::new(tl!("Colors the selected lines of the take with the current color. Right-click for other colors.")),
        "script.help" => Explain::new(tl!("Opens help about working with scripts.")),
        "script.help.showScript" => Explain::new(tl!("Opens a practice script you can try things on.")),
        "script.help.openGuide" => Explain::new(tl!("Opens the script guide in your web browser.")),
        k if like("script.take.*.bottomHandle", k) => Explain::new(tl!("Command or Ctrl drag to change the last line this take covers.")),
        k if like("script.slate.*.thumbnail", k) => Explain::new(tl!("Selects this camera setup (the group of takes filmed from one position).")),
        k if like("script.take.*.topHandle", k) => Explain::new(tl!("Command or Ctrl drag to change the first line this take covers.")),
        k if like("script.take.*.line.*", k) => Explain::new(tl!("Selects this take (one filmed attempt) at this line of the script.")),
        k if like("script.scene.option.*", k) || like("script.page.option.*", k) => Explain::new(tl!("Jumps to the line of the script with this number.")),
        k if like("script.scene.*", k) => Explain::new(tl!("Selects the line with this scene number. Double-click to change it.")),
        k if like("script.color.*", k) => {
            Explain::new(tl!("Makes this the current color. Then click the color button to color the selected lines of the take."))
        }
        k if like("script.page.*", k) => Explain::new(tl!("Selects the line with this page number. Double-click to change it.")),
        k if like("script.mark.*", k) => {
            Explain::new(tl!("Jumps the Source monitor to the time of this mark. Command or Ctrl drag moves the mark to another line."))
        }
        _ => return None,
    })
}

/// The keyboard and mouse shortcuts window.
fn shortcuts(key: &str) -> Option<Explain> {
    Some(match key {
        "shortcuts.undo" => {
            Explain::new(tl!("Takes back your last shortcut change in this window.")).needs(tl!("Change a shortcut first, or answer the question above."))
        }
        "shortcuts.redo" => Explain::new(tl!("Puts back the shortcut change you just undid.")).needs(tl!("Undo a change first, or answer the question above.")),
        "shortcuts.resetAll" => Explain::new(tl!("Asks first, then puts every keyboard shortcut back to how it came."))
            .needs(tl!("Change a shortcut first, or answer the question above.")),
        "shortcuts.delete" => Explain::new(tl!("Asks first, then deletes the chosen set of shortcuts."))
            .needs(tl!("Choose a set you made (not a built-in one), or answer the question below.")),
        "shortcuts.export" => Explain::new(tl!("Saves this set of shortcuts to a file.")),
        "shortcuts.import" => Explain::new(tl!("Loads a set of shortcuts from a file.")),
        "shortcuts.context" => {
            Explain::new(tl!("FilmCraft lists every command under each of these choices. Where a new key works is chosen under Context, not here."))
        }
        "shortcuts.clashes" => Explain::new(tl!("Lists only the commands that share their keys with another command, so you can change one of them.")),
        "shortcuts.assignKey" => Explain::new(tl!("Gives the key you picked to the selected command. A command that used it in the same place loses it."))
            .needs(tl!("Select a command first, or answer the question below.")),
        k if like("shortcuts.keyHolder.*", k) => Explain::new(tl!("Goes to this command in the list. No shortcut is changed.")),
        "shortcuts.message.goToConflict" => Explain::new(tl!("Goes to the command that lost these keys, so you can give it other ones.")),
        "shortcuts.prompt.resetAll" => Explain::new(tl!("Puts every keyboard shortcut back to how it came. Undo in this window takes it back.")),
        "shortcuts.prompt.delete" => {
            Explain::new(tl!("Deletes this set of shortcuts. Undo does not bring it back; only Cancel at the bottom of this window does."))
        }
        "shortcuts.prompt.save" => Explain::new(tl!("Saves your changes, then goes on. Changes to a built-in set are saved as a new set.")),
        "shortcuts.prompt.dontSave" => {
            Explain::new(tl!("Throws away the changes to this set that are not saved yet, then goes on. Undo does not bring them back."))
        }
        "shortcuts.setForm.basedOn" => Explain::new(tl!("Chooses which shortcuts the new set starts with: the ones shown now, or those of a saved set.")),
        "shortcuts.setForm.ok" => Explain::new(tl!("Makes the new set, or gives the current set its new name. A name another set has is not accepted."))
            .needs(tl!("Type a name first, or answer the question below.")),
        k if k.starts_with("shortcuts.detail.") => return shortcut_detail(k),
        "shortcuts.mouse.assign.back" => Explain::new(tl!("Makes the Back side button of the mouse run the selected command."))
            .needs(tl!("Select a command first, or answer the question below.")),
        "shortcuts.mouse.assign.forward" => Explain::new(tl!("Makes the Forward side button of the mouse run the selected command."))
            .needs(tl!("Select a command first, or answer the question below.")),
        "shortcuts.mouse.resetAll" => {
            Explain::new(tl!("Puts all mouse actions back to how they came.")).needs(tl!("Change a mouse action first, or answer the question below."))
        }
        k if like("shortcuts.mouse.reset.*", k) => Explain::new(tl!("Gives this mouse side button its normal job back: moving back or forward in folders.")),
        k if like("shortcuts.mouse.tool.*", k) => Explain::new(tl!("Shows what the mouse does while this tool is active.")),
        k if like("shortcuts.mouse.open.*", k) => Explain::new(tl!("Shows the choices for what this mouse click or drag does.")),
        k if like("shortcuts.mouse.pick.*", k) => Explain::new(tl!("Sets what this mouse action does while you hold that key.")),
        k if like("shortcuts.section.*", k) => Explain::new(tl!("Lists only the commands of this group. Click again to list all.")),
        k if like("shortcuts.key.*", k) || like("shortcuts.numpad.*", k) => {
            Explain::new(tl!("Shows what this key does and selects that command. While recording a shortcut, it uses this key."))
        }
        k if like("shortcuts.cell.*", k) => Explain::new(tl!("Click, then press new keys for this command. Keys already in use move to this command.")),
        k if like("shortcuts.mod.*", k) => Explain::new(tl!("Shows the shortcuts as if you hold this key. Click again to let it go.")),
        _ => return None,
    })
}

/// The selected command's own shortcuts, beside the list of the shortcuts window.
fn shortcut_detail(key: &str) -> Option<Explain> {
    Some(match key.strip_prefix("shortcuts.detail.")? {
        "new" => Explain::new(tl!("Click, then press keys to add them to this command. Another command that used them in the same place loses them.")),
        "typeMore" => Explain::new(tl!("Lets you type the keys as text, for example Cmd+Shift+K. Press Enter, then click Assign.")),
        "context" => {
            Explain::new(tl!("Chooses in which panel the next key you add to this command works. Default is the place where the command normally works."))
        }
        "assign" => Explain::new(tl!("Gives the typed keys to this command. A command that used them in the same place loses them."))
            .needs(tl!("Click Type… and enter keys first, or answer the question below.")),
        "useDefault" => Explain::new(tl!("Gives this command back the keys it came with. Undo in this window takes it back."))
            .needs(tl!("Change its keys first, or answer the question below.")),
        "clear" => Explain::new(tl!("Removes all keys of this command. Undo in this window brings them back."))
            .needs(tl!("Give this command a key first, or answer the question below.")),
        k if like("replace.*", k) => {
            Explain::new(tl!("Click, then press new keys to use instead of these. Another command that used them in the same place loses them."))
        }
        k if like("remove.*", k) => Explain::new(tl!("Takes these keys away from the command. Undo in this window brings them back.")),
        k if like("holder.*", k) => Explain::new(tl!("Goes to the command that has these keys now. No shortcut is changed.")),
        k if like("shadow.*", k) => {
            Explain::new(tl!("Goes to another command with the same keys. It works in another place, so both keep them. No shortcut is changed."))
        }
        _ => return None,
    })
}

/// The Settings window.
fn settings(key: &str) -> Option<Explain> {
    Some(match key {
        "settings.general.whenOpeningProject"
        | "settings.general.projectsDoubleClick"
        | "settings.general.projectsOptDoubleClick"
        | "settings.general.showEventIndicator"
        | "settings.general.showWorkspaceResetWarning"
        | "settings.general.showProjectLoadErrors"
        | "settings.general.showCompatibilityIssues"
        | "settings.general.showProjectBinInTab"
        | "settings.general.showMaskTrackerPreview"
        | "settings.audio.sumToMonoInSource"
        | "settings.audio.muteInputDuringRecording"
        | "settings.audio.generateWaveformsOnImport"
        | "settings.audio.multithreadedWaveforms"
        | "settings.audio.renderAudioWithVideo"
        | "settings.audio.autoTagAudioTypes"
        | "settings.audio.alwaysOverrideAudioTags"
        | "settings.audio.editInAuditionLocation"
        | "settings.color.displayColorManagement"
        | "settings.color.extendedDynamicRange"
        | "settings.color.hdrGraphicsWhite"
        | "settings.graphics.hindiDigits"
        | "settings.graphics.paragraphDirection"
        | "settings.graphics.textLineJoin"
        | "settings.graphics.textMiterLimit"
        | "settings.graphics.textLineCap"
        | "settings.graphics.backgroundFill"
        | "settings.graphics.missingFontReplacement"
        | "settings.graphics.emojiFont"
        | "settings.graphics.shapeLineJoin"
        | "settings.graphics.shapeMiterLimit"
        | "settings.graphics.shapeLineCap"
        | "settings.graphics.captionFont"
        | "settings.graphics.captionMonospaceOnly"
        | "settings.graphics.cea708Wide"
        | "settings.labels.defaults.bin"
        | "settings.labels.defaults.captions"
        | "settings.mediaAnalysis.analyzeImportedMedia"
        | "settings.media.timecode"
        | "settings.media.frameCount"
        | "settings.media.writeXmpId"
        | "settings.media.validateContentCredentials"
        | "settings.media.writeClipMarkersToXmp"
        | "settings.media.enableXmpLinking"
        | "settings.media.includeCaptionsOnImport"
        | "settings.media.autoHideDependentClips"
        | "settings.media.resumeGrowingPlayback"
        | "settings.media.hardwareDecoding"
        | "settings.media.proresHardwareEncoding"
        | "settings.media.allowDuplicateMedia"
        | "settings.media.createFolderForImportedProjects"
        | "settings.mediaCache.saveNextToMedia"
        | "settings.mediaCache.databaseLocation"
        | "settings.mediaCache.databaseLocation.browse"
        | "settings.playback.pauseEncoderQueue"
        | "settings.playback.disableVideoInBackground"
        | "settings.plugins.developerMode"
        | "settings.timeline.monoMediaTracks"
        | "settings.timeline.stereoMediaTracks"
        | "settings.timeline.surroundMediaTracks"
        | "settings.timeline.multichannelMonoMediaTracks"
        | "settings.timeline.focusTimelineOnEdit"
        | "settings.timeline.outOfSyncUnlinked"
        | "settings.timeline.matchFrameSetsIn"
        | "settings.timeline.addTracksAutomatically"
        | "settings.trim.largeTrimOffsetAudio"
        | "settings.trim.toolChangesTrimType"
        | "settings.trim.shiftOverlappingClips"
        | "settings.trim.rippleAddsEdits"
        | "settings.trim.dynamicRippleUpdates" => Explain::new(tl!("Not working yet: FilmCraft saves this choice, but changing it has no effect.")),
        "settings.general.interfaceLanguage" => Explain::new(tl!("Chooses the language of the menus and buttons.")),
        "settings.general.atStartup" => Explain::new(tl!("Chooses what opens when FilmCraft starts.")),
        "settings.general.binsDoubleClick" => {
            Explain::new(tl!("Chooses how a folder (bin) opens when you double-click it: in place, in a new tab or in a new window."))
        }
        "settings.general.binsCmdDoubleClick" => Explain::new(tl!("Chooses how a folder (bin) opens when you hold Command or Ctrl and double-click it.")),
        "settings.general.binsOptDoubleClick" => Explain::new(tl!("Chooses how a folder (bin) opens when you hold Option or Alt and double-click it.")),
        "settings.general.defaultOutputFolder" | "settings.general.defaultOutputFolder.browse" => {
            Explain::new(tl!("Chooses the folder where new exports are saved unless you pick another."))
        }
        "settings.general.showToolTips" => {
            Explain::new(tl!("Shows a small text box when the pointer rests on a button. Off hides these boxes and explanations."))
        }
        "settings.general.showRichToolTips" => {
            Explain::new(tl!("Shows these longer explanations when you rest the pointer on a button.")).needs(tl!("Turn on Show Tool Tips first."))
        }
        "settings.general.toolTipWait" => Explain::new(tl!("How many seconds the pointer must rest before a longer explanation appears."))
            .needs(tl!("Turn on Show Tool Tips and Show Rich Tool Tips first.")),
        "settings.appearance.highlightColor" => Explain::new(tl!("Chooses the color of selections and highlights.")),
        "settings.appearance.uiScale" => Explain::new(tl!("Makes all text and buttons of the app bigger or smaller.")),
        "settings.audio.automatchTime" => Explain::new(tl!("How long a mixer slider takes to return to the earlier level after you let it go.")),
        "settings.audio.mixdownType" => Explain::new(tl!("Chooses which speakers of 5.1 surround sound are kept when it plays in stereo.")),
        "settings.audio.largeVolumeAdjustment" => Explain::new(tl!("How many dB the volume changes with the large volume step.")),
        "settings.audio.scrubAudio" => Explain::new(tl!("Plays short bits of sound while you drag through the video.")),
        "settings.audio.timeUnitsInSource" => Explain::new(tl!("Shows times in the Source monitor in fine sound units instead of frames.")),
        "settings.audio.maintainPitchShuttling" => {
            Explain::new(tl!("Keeps voices at normal height when you play forward faster or slower, also in the Source monitor. It does nothing backward."))
        }
        "settings.audio.linearKeyframeThinning" => Explain::new(tl!("When recording volume moves, drops points that lie on a straight line anyway.")),
        "settings.audio.minimumTimeIntervalThinning" => Explain::new(tl!("When recording volume moves, keeps points at least a set time apart.")),
        "settings.audioHardware.deviceClass" => Explain::new(tl!("Chooses the sound system of your computer that FilmCraft uses.")),
        "settings.audioHardware.defaultInput" => Explain::new(tl!("Chooses the microphone or other sound input used for recording.")),
        "settings.audioHardware.defaultOutput" => Explain::new(tl!("Chooses the speakers or headphones that play the sound.")),
        "settings.audioHardware.bufferSize" => Explain::new(tl!("How much sound is prepared ahead. Smaller reacts faster but can crackle.")),
        "settings.audioHardware.sampleRate" => Explain::new(tl!("How many sound samples per second your sound device runs at.")),
        "settings.audioHardware.forceDocumentRate" => Explain::new(tl!("Tries to set the sound device to the same sample rate as your sequence.")),
        "settings.autoSave.enabled" => {
            Explain::new(tl!("Keeps backup copies of your project at regular times. Your own project file is saved only if the choice below is on."))
        }
        "settings.autoSave.saveCurrentProject" => {
            Explain::new(tl!("Auto save also writes your changes into the open project file, not only into backup copies."))
                .needs(tl!("Turn on automatic saving first."))
        }
        "settings.autoSave.recoveryJournal" => Explain::new(tl!("Keeps a copy of unsaved changes, offered to you if the app quits by surprise.")),
        "settings.graphics.ligatures" => {
            Explain::new(tl!("New titles join some letter pairs, such as f and i, into one shape. Titles you already have do not change."))
        }
        "settings.graphics.smartQuotes" => {
            Explain::new(tl!("Turns straight quote marks into curly ones when a new title is made. Text you type later does not change."))
        }
        "settings.graphics.defaultFont" => Explain::new(tl!("Chooses the font new titles start with. Titles you already have do not change.")),
        "settings.labelPresets.save" => Explain::new(tl!("Asks for a name, then saves the current label names and colors as a new preset.")),
        "settings.labelPresets.ok" => {
            Explain::new(tl!("Saves the label names and colors as a new preset file right away. A name that another preset has is not accepted."))
        }
        "settings.labelPresets.import" => Explain::new(tl!(
            "Loads label names and colors into your presets right away. Your own preset with the same name is replaced for good. Press OK to use it."
        )),
        "settings.labelPresets.export" => Explain::new(tl!("Saves the label names and colors to a file you choose.")),
        "settings.labelPresets.folder" => Explain::new(tl!("Opens the folder on your computer where label presets are kept.")),
        "settings.labelPresets.delete" => {
            Explain::new(tl!("Deletes the chosen label preset file right away. This cannot be undone.")).needs(tl!("Built-in presets cannot be deleted."))
        }
        "settings.labels.defaults.movie" => Explain::new(tl!("Chooses the label color that new files with picture and sound get.")),
        "settings.labels.defaults.video" => Explain::new(tl!("Chooses the label color that new video files without sound get.")),
        "settings.labels.defaults.audio" => Explain::new(tl!("Chooses the label color that new sound files get.")),
        "settings.labels.defaults.still" => Explain::new(tl!("Chooses the label color that new still pictures get.")),
        "settings.labels.defaults.sequence" => Explain::new(tl!("Chooses the label color that new sequences get.")),
        "settings.labels.defaults.dynamicLink" => Explain::new(tl!("Chooses the label color that new clips linked from EffectCraft get.")),
        "settings.media.indeterminateTimebase" => Explain::new(tl!("Frames per second used for files that do not say their own, such as still pictures.")),
        "settings.media.defaultMediaScaling" => {
            Explain::new(tl!("Chooses how pictures of a different size are fitted when you add them to a sequence. Clips already there do not change."))
        }
        "settings.media.enableProxies" => Explain::new(tl!("Plays small copies (proxies) of your videos, where made, for smoother editing.")),
        "settings.media.importImageSequences" => Explain::new(tl!("Imports numbered pictures as one video clip.")),
        "settings.media.findMedia" => Explain::new(tl!("Chooses where FilmCraft looks first for your files when a project opens.")),
        "settings.media.refreshGrowingFiles" => Explain::new(tl!("Checks files that are still being recorded and updates their length.")),
        "settings.media.exportVersionNumber" => Explain::new(tl!("Adds a number to export file names, so older files are not replaced.")),
        "settings.mediaAnalysis.cacheResults" => Explain::new(tl!("Chooses where results of analysis and transcripts are kept for reuse.")),
        "settings.mediaAnalysis.autoTranscribe" => Explain::new(tl!("Writes out the speech of clips by itself.")),
        "settings.mediaAnalysis.autoTranscribeScope" => {
            Explain::new(tl!("Chooses which clips are written out automatically.")).needs(tl!("Turn on automatic transcription first."))
        }
        "settings.mediaAnalysis.speakerLabeling" => Explain::new(tl!("Chooses whether transcripts mark who is speaking.")),
        "settings.mediaAnalysis.languageAutoDetect" => Explain::new(tl!("Finds out by itself which language is spoken.")),
        "settings.mediaAnalysis.defaultLanguage" => {
            Explain::new(tl!("Chooses the language used for writing out speech. Not used while finding the language automatically is on."))
        }
        "settings.mediaAnalysis.whisperModel" => Explain::new(tl!("Chooses the speech model. Bigger ones are more accurate but slower and need more space.")),
        "settings.mediaAnalysis.removeSpeechModel" => {
            Explain::new(tl!("Click twice to delete the downloaded speech model. To use it again you must download it again."))
                .needs(tl!("Wait until the model is no longer in use."))
        }
        "settings.mediaAnalysis.keepSpeechModel" => Explain::new(tl!("Keeps the speech model and cancels removing it.")),
        "settings.mediaCache.location" | "settings.mediaCache.location.browse" => {
            Explain::new(tl!("Chooses the folder for the media cache, files FilmCraft makes to work faster."))
        }
        "settings.mediaCache.clean" => {
            Explain::new(tl!("Deletes the cache files right away. This cannot be undone, but FilmCraft makes them again when needed."))
        }
        "settings.mediaCache.management" => Explain::new(tl!("Chooses when old cache files are deleted automatically.")),
        "settings.playback.draftDecode" => Explain::new(tl!("At lower playback resolution, reads H.264 video faster with slightly lower quality.")),
        "settings.playback.hardwareDecoding" => Explain::new(tl!("Auto lets the video chip of your computer read video files. Off uses the processor.")),
        "settings.playback.enableTransmit" => Explain::new(tl!("Sending video to an external screen is not available yet.")),
        "settings.timeline.autoScroll" => Explain::new(tl!("Chooses how the timeline follows the current time while playing.")),
        "settings.timeline.mouseScrolling" => Explain::new(tl!("Chooses whether the mouse wheel moves the timeline sideways or up and down.")),
        "settings.timeline.videoTransitionUnit" | "settings.timeline.stillImageUnit" => {
            Explain::new(tl!("Chooses whether this default length is counted in frames or seconds."))
        }
        "settings.timeline.audioTransitionUnit" => Explain::new(tl!(
            "Chooses frames or seconds for this default length. While Edit Audio Between Frames is on, seconds are not rounded to whole frames."
        )),
        "settings.timeline.showEffectControls" => Explain::new(tl!("Opens the Effect Controls panel when you click a clip or transition.")),
        "settings.timeline.hideZoomedKeyframes" => Explain::new(tl!(
            "Zoomed out past the Zoom Limit, clips show no keyframe points, and low tracks no transitions. The Pen tool still shows keyframes, except on low tracks."
        )),
        "settings.timeline.keyframeZoomLimit" => {
            Explain::new(tl!("How wide one second must be drawn for keyframe points to show. A higher number hides them sooner."))
                .needs(tl!("Turn on the setting above first."))
        }
        "settings.timeline.motionBlurOnKeyframes" => Explain::new(tl!("Clips you animate get motion blur, a smear that makes movement look natural.")),
        "settings.timeline.rippleDeleteClipUnderPlayhead" => Explain::new(tl!(
            "With nothing selected, the Ripple Delete keys (on Windows not Shift+Delete) remove the clip at the current time on a targeted track and close the gap."
        )),
        "settings.timeline.snapPlayhead" => Explain::new(tl!("With Snap on, the current time line jumps to cuts and markers when dragged.")),
        "settings.timeline.returnToBeginning" => Explain::new(tl!("Pressing Play at the end starts again from the beginning.")),
        "settings.timeline.playAfterRendering" => Explain::new(tl!("Starts playing when preview rendering finishes.")),
        "settings.timeline.clipMismatchWarning" => Explain::new(tl!("Asks you when the first clip does not match the sequence settings.")),
        "settings.timeline.restoreOpenSequences" => Explain::new(tl!("Opens the same sequences again when you open a project.")),
        "settings.timeline.dropImportToTimeline" => Explain::new(tl!("A file dropped on the timeline is placed there, not only imported.")),
        "settings.timeline.selectionFollowsPlayhead" => Explain::new(tl!("Selects the clip under the current time automatically.")),
        "settings.trim.selectionToolRollRipple" => Explain::new(tl!("The Selection tool can move cuts (roll and ripple trim) without holding a key.")),
        "settings.trim.playheadDeterminesLoop" => Explain::new(tl!("In trim view, looping playback plays around the current time instead of around the cut.")),
        "settings.craftLink.effectcraftPath" => Explain::new(tl!("Where EffectCraft is installed. Leave it empty to find it automatically.")),
        "settings.integrations.connectAgents" => Explain::new(tl!("Lets AI programs on this computer open, change and save projects in this window.")),
        "settings.help" => Explain::new(tl!("Opens the help page about these settings in your web browser.")),
        "settings.reset" => Explain::new(tl!("Puts the settings on this page back to their first values. Nothing is saved until you press OK.")),
        k if like("settings.labels.colors.*.color", k) => Explain::new(tl!("Changes the color of this label, used to group clips by color.")),
        _ => return None,
    })
}

/// Buttons of shared widgets, number fields and lists.
fn more_buttons(key: &str) -> Option<Explain> {
    Some(match key {
        "audioGain.set.value" => {
            Explain::new(tl!("The number of dB (a unit of loudness) used by Set Gain to. Type it or drag.")).needs(tl!("Choose Set Gain to first."))
        }
        "audioGain.adjust.value" => Explain::new(tl!("How many dB (a unit of loudness) are added to each gain. A minus number makes them quieter."))
            .needs(tl!("Choose Adjust Gain by first.")),
        "audioGain.normalizeMax.value" => {
            Explain::new(tl!("The level in dB that the loudest moment of all selected clips should reach. Above 0 the sound can distort."))
                .needs(tl!("Choose this option first."))
        }
        "audioGain.normalizeAll.value" => {
            Explain::new(tl!("The level in dB that the loudest moment of every clip should reach. Above 0 the sound can distort."))
                .needs(tl!("Choose this option first."))
        }
        "colorMatte.width" => Explain::new(tl!("How wide the new single color picture is, in pixels (picture dots).")),
        "colorMatte.height" => Explain::new(tl!("How high the new single color picture is, in pixels (picture dots).")),
        "levelSpeech.preset" => Explain::new(tl!("Chooses saved Level Speech settings and fills them in below.")),
        "levelSpeech.presets.save" => Explain::new(tl!("Asks for a name, then saves the settings below as a new preset to use again.")),
        "levelSpeech.target" => Explain::new(tl!("The loudness speech is brought to, in LUFS (a unit of how loud it seems). A higher number is louder.")),
        "makeSubclip.startFrame" | "editSubclip.startFrame" => {
            Explain::new(tl!("Where the part kept in the subclip (a shorter piece of the clip) starts, counted in frames."))
        }
        "makeSubclip.endFrame" | "editSubclip.endFrame" => {
            Explain::new(tl!("Where the part kept in the subclip (a shorter piece of the clip) ends, counted in frames."))
        }
        "normalizeMix.db" => Explain::new(tl!("The level in dB that the loudest moment of the whole mix should reach. Above 0 the sound can distort.")),
        "offlineFile.fps" => Explain::new(tl!("Frames per second of the placeholder for the missing file.")).needs(tl!("Tick the picture (video) box first.")),
        "offlineFile.seconds" => Explain::new(tl!("How long the placeholder for the missing file is, in seconds.")),
        "projectSettings.ingest.action" => {
            Explain::new(tl!("Chooses what happens to imported files: copy them, convert them, or make proxies (small copies)."))
        }
        "projectSettings.renderer" => {
            Explain::new(tl!("Chooses what draws the picture: the graphics card (GPU), or only the processor (CPU), which is slower."))
        }
        "replaceFonts.to" => Explain::new(tl!("Chooses the new font that takes the place of the one on the left.")),
        "sequenceSettings.width" => Explain::new(tl!("How wide the picture of the sequence is, in pixels (picture dots).")),
        "sequenceSettings.height" => Explain::new(tl!("How high the picture of the sequence is, in pixels (picture dots).")),
        "tts.pace.field" => Explain::new(tl!("How fast the voice speaks, as a number. 1 is normal.")),
        k if like("panel.tab.*.strip.more", k) => Explain::new(tl!("Lists the tabs of this group. Click a name there to show that panel.")),
        "shortcuts.filter" => Explain::new(tl!("Chooses which commands the list shows, for example only the ones you changed or that clash.")),
        "shortcuts.set" => Explain::new(tl!("Chooses which saved set of shortcuts is in use. If you changed this one, it asks to save first.")),
        "shortcuts.new" => Explain::new(tl!("Makes a new set of shortcuts, copied from the current one or from another set, under a name you type.")),
        "shortcuts.rename" => Explain::new(tl!("Gives the current set of shortcuts a new name."))
            .needs(tl!("Choose a set you made (not a built-in one), or answer the question below.")),
        "shortcuts.save" => Explain::new(tl!("Saves your changes in the current set. For a built-in set, it asks for a name for a new one."))
            .needs(tl!("Change a shortcut first, or answer the question below.")),
        "shortcuts.revert" => Explain::new(tl!("Puts back the keys saved in this set and drops your unsaved changes. Undo brings them back."))
            .needs(tl!("Change a shortcut first, or answer the question below.")),
        "shortcuts.keyboard" => Explain::new(tl!("Shows or hides the drawing of the keyboard, which shows what each key does.")),
        "shortcuts.searchKey" => Explain::new(tl!("Click, then press keys: the list shows only the commands that use those keys.")),
        k if like("shortcuts.add.*", k) => {
            Explain::new(tl!("Click, then press the keys you want for this command. Keys another command uses move to this one."))
        }
        k if like("shortcuts.restore.*", k) => Explain::new(tl!("Gives this command back the keys it came with. Undo in this window takes it back."))
            .needs(tl!("Change its keys first, or answer the question below.")),
        "settings.appearance.mode" => Explain::new(tl!("Chooses a light look, a dark look, or the same as your computer.")),
        "settings.appearance.contrast" => Explain::new(tl!("Chooses how strongly text and controls stand out, or follows your computer.")),
        "settings.appearance.motion" => Explain::new(tl!("Chooses whether menus and panels move smoothly or change at once, or follows your computer.")),
        // the star on the chip of a theme, before the chip itself
        k if like("settings.appearance.theme.*.favorite", k) => {
            Explain::new(tl!("Adds this theme to your favorites, or takes it out. The colors of the app do not change. Press OK to keep it."))
        }
        k if like("settings.appearance.theme.light.*", k) => {
            Explain::new(tl!("Uses these colors for the app when it is light. Press OK to keep it. Right-click for favorites."))
        }
        k if like("settings.appearance.theme.dark.*", k) => {
            Explain::new(tl!("Uses these colors for the app when it is dark. Press OK to keep it. Right-click for favorites."))
        }
        "settings.labelPresets.list" => Explain::new(tl!("Chooses a saved set of label names and colors. Press OK to use it.")),
        "settings.audio.minimumTimeMs" => {
            Explain::new(tl!("The shortest time between two saved volume or pan points.")).needs(tl!("Turn on the choice above first."))
        }
        "settings.audio.sourceVolume" => Explain::new(tl!("How loud the Source monitor plays every clip, in dB. It is only for listening, not the clips.")),
        "settings.audioHardware.mapLeft" => Explain::new(tl!("The number of the output on your sound device that gets the left channel. 0 is the first.")),
        "settings.audioHardware.mapRight" => Explain::new(tl!("The number of the output on your sound device that gets the right channel. 0 is the first.")),
        "settings.autoSave.intervalMinutes" => {
            Explain::new(tl!("How many minutes pass between two backup copies of your project.")).needs(tl!("Turn on automatic saving first."))
        }
        "settings.autoSave.maxVersions" => Explain::new(tl!("How many backup copies are kept. When there are more, the oldest ones are deleted."))
            .needs(tl!("Turn on automatic saving first.")),
        "settings.autoSave.recoveryIntervalSeconds" => {
            Explain::new(tl!("The most seconds your unsaved changes can be missing from the recovery copy used after a crash."))
                .needs(tl!("Turn on the recovery copy first."))
        }
        "settings.media.growingRefreshSeconds" => {
            Explain::new(tl!("How often FilmCraft looks at files that are still being recorded, in seconds.")).needs(tl!("Turn on the choice above first."))
        }
        "settings.mediaCache.olderThanDays" => {
            Explain::new(tl!("Cache files (temporary files) older than this are deleted. Used only when Policy above is set to delete by age."))
        }
        "settings.mediaCache.maxSizeGb" => Explain::new(tl!(
            "When the cache (temporary files) is bigger than this, the oldest are deleted. Used only when Policy above is set to delete by size."
        )),
        "settings.memory.frameCacheMb" => Explain::new(tl!("How much memory, in MB, keeps pictures ready for the monitors and thumbnails.")),
        "settings.memory.ramReservedGb" => {
            Explain::new(tl!("Memory, in GB, left free for other programs. When little is left, long recordings are turned into text in parts."))
        }
        "settings.playback.prerollSeconds" => Explain::new(tl!("How many seconds play before the spot you check, for example with Play Around.")),
        "settings.playback.postrollSeconds" => Explain::new(tl!("How many seconds play after the spot you check, for example with Play Around.")),
        "settings.playback.startWaitSeconds" => Explain::new(tl!("The longest time playback waits for pictures to be ready before it starts.")),
        "settings.playback.linedScriptPrerollSeconds" => {
            Explain::new(tl!("How many seconds play before a marked line when you jump to it from the Script panel."))
        }
        "settings.playback.stepManyFrames" => {
            Explain::new(tl!("How many frames Shift with the Left or Right arrow key jumps: in the sequence, or in the Source monitor after you click there."))
        }
        "settings.timeline.videoTransitionDuration" => Explain::new(tl!("How long a new picture transition (the change between two clips) is.")),
        "settings.timeline.audioTransitionDuration" => Explain::new(tl!("How long a new sound transition (the change between two clips) is.")),
        "settings.timeline.stillImageDuration" => Explain::new(tl!("How long a still picture is when you put it on the Timeline.")),
        "settings.timeline.motionBlurAngle" => {
            Explain::new(tl!("How strong the motion blur (smear of moving things) is, in degrees. A higher number smears more."))
                .needs(tl!("Turn on motion blur above first."))
        }
        "settings.trim.largeTrimOffset" => Explain::new(tl!("How many frames the big trim buttons move a cut at once.")),
        _ => return None,
    })
}
