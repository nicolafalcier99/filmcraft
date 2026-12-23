//! Everything else: graphics and templates, captions and transcripts, markers, history, export, sequence settings,
//! Settings, the Plug-ins panel, the shortcuts window, agents, voice-over and the dialogs.

use super::{Explain, like};

/// The explanation of the button keyed or commanded `key`.
pub(super) fn explain(key: &str) -> Option<Explain> {
    more_buttons(key).or_else(|| {
        dialogs(key)
            .or_else(|| color(key))
            .or_else(|| export(key))
            .or_else(|| text(key))
            .or_else(|| script(key))
            .or_else(|| shortcuts(key))
            .or_else(|| settings(key))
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
            Explain::new(tl!("Chooses where the new tracks go among the tracks you already have."))
        }
        "addTracks.audio.type" | "addTracks.submix.type" => {
            Explain::new(tl!("Chooses how many sound channels the new tracks have, for example mono, stereo or 5.1 surround."))
        }
        "deleteTracks.video" | "deleteTracks.audio" | "deleteTracks.captions" => {
            Explain::new(tl!("When ticked, OK deletes the tracks of this kind chosen below, with everything on them. Undo brings them back."))
        }
        "deleteTracks.ok" => {
            Explain::new(tl!("Deletes the tracks chosen above with everything on them. One video and one audio track always stay. Undo brings them back."))
        }
        "searchBin.column" => Explain::new(tl!("Chooses which piece of information about your files the search reads.")),
        "searchBin.operator" => Explain::new(tl!("Chooses how your text must match, for example contains or starts with.")),
        "automate.ordering.sort" => Explain::new(tl!("Uses the order the clips have in the project's folders (bins), not the order you clicked them.")),
        "automate.ordering.selection" => Explain::new(tl!("Puts the clips into the sequence in the order you clicked them.")),
        "automate.placement.sequentially" => Explain::new(tl!("Places the clips one after another, starting at the current time.")),
        "automate.placement.unnumberedMarkers" => {
            Explain::new(tl!("Places one clip at each marker of the sequence that has no name. Clips left over are not placed."))
        }
        "automate.method.insert" => Explain::new(tl!("Adds the clips and pushes what is already in the sequence later.")),
        "automate.method.overwrite" => Explain::new(tl!("Puts the clips over what is already there, which replaces that part of the sequence.")),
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
        "transcribe.diarize" => Explain::new(tl!("Tries to tell the speakers apart and label who says what.")),
        "transcribe.track" => Explain::new(tl!("Chooses whose speech is written out: the whole mix or one sound track.")),
        "saveTemplate.ok" => {
            Explain::new(tl!("Saves this project as a template, a starting point for new projects. A template with the same name is replaced."))
        }
        "colorMatte.seconds" => Explain::new(tl!("How long the new single color clip lasts.")),
        "sourceSettings.whiteBalance.asShot" => Explain::new(tl!("Uses the color temperature the camera recorded.")),
        "sourceSettings.whiteBalance.custom" => Explain::new(tl!("Lets you set the color temperature and tint yourself.")),
        "sourceSettings.demosaic.high" => Explain::new(tl!("Turns raw camera data into the picture with the best quality, but slower.")),
        "sourceSettings.demosaic.fast" => Explain::new(tl!("Turns raw camera data into the picture faster, with a little less quality.")),
        "sourceSettings.reset" => Explain::new(tl!("Puts these raw camera settings back to what the camera recorded. It takes effect when you press OK.")),
        "guides.manage.apply" => Explain::new(tl!("Replaces the guide lines on the monitor with the ones saved in the selected template.")),
        "guides.manage.delete" => Explain::new(tl!("Deletes the selected guide template from your saved list. This cannot be undone.")),
        "guides.add.position" => Explain::new(tl!("Where the new guide line goes, counted in pixels from the edge of the picture.")),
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
        "pasteAttributes.timeRemapping" => Explain::new(tl!("When ticked, Paste gives the selected clips the copied speed changes over time.")),
        "removeAttributes.timeRemapping" => Explain::new(tl!("When ticked, OK removes the speed changes of the selected clips, so they play at normal speed.")),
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
        "offlineFile.width" | "offlineFile.height" => Explain::new(tl!("Picture size in pixels of the placeholder for the missing file.")),
        "makeSubclip.restrictTrims" | "editSubclip.restrictTrims" => {
            Explain::new(tl!("Stops the short clip from being made longer than the start and end you chose."))
        }
        "editSubclip.convertToMaster" => {
            Explain::new(tl!("Turns this short clip into a normal clip of the whole file, with the chosen part marked. No file on disk is changed."))
        }
        "frameHold.enabled" => Explain::new(tl!("Freezes the picture of the selected clips on one frame. Untick to remove the freeze.")),
        "frameHold.holdOn.in" => Explain::new(tl!("Freezes on the first frame of the clip in the timeline (its In point).")),
        "frameHold.holdOn.out" => Explain::new(tl!("Freezes on the last frame of the clip in the timeline (its Out point).")),
        "frameHold.holdOn.playhead" => Explain::new(tl!("Freezes on the frame at the current time in the timeline.")),
        "frameHold.holdOn.sourceTimecode" => Explain::new(tl!("Freezes on the frame with the time you type, counted by the file's own clock.")),
        "frameHold.holdOn.sequenceTime" => Explain::new(tl!("Freezes on the frame at the time you type, counted in the sequence.")),
        "frameHold.holdFilters" => Explain::new(tl!("Keeps the effects still too, as they are on the frozen frame.")),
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
        "sync.method.in" => Explain::new(tl!("Lines the clips up at their In points (where the marked part starts).")),
        "sync.method.out" => Explain::new(tl!("Lines the clips up at their Out points (where the marked part ends).")),
        "sync.method.timecode" => Explain::new(tl!("Lines the clips up by timecode, the clock recorded in each file.")),
        "sync.method.marker" => Explain::new(tl!("Lines the clips up on their first marker, or on the marker with the name you type.")),
        "sync.method.audio" => Explain::new(tl!("Lines the clips up by comparing their sound.")),
        "sync.ignoreHours" => Explain::new(tl!("Compares only minutes, seconds and frames of the timecode, not the hours.")),
        "merge.method.in" => Explain::new(tl!("Lines the clips up at their In points (where the marked part starts).")),
        "merge.method.out" => Explain::new(tl!("Lines the clips up at their Out points (where the marked part ends).")),
        "merge.method.timecode" => Explain::new(tl!("Lines the clips up by timecode, the clock recorded in each file.")),
        "merge.method.marker" => Explain::new(tl!("Lines the clips up on their first marker, or on the marker with the name you type.")),
        "merge.method.audio" => Explain::new(tl!("Lines the clips up by comparing their sound.")),
        "merge.ignoreHours" => Explain::new(tl!("Compares only minutes, seconds and frames of the timecode, not the hours.")),
        "mcam.method.in" => Explain::new(tl!("Lines the clips up at their In points (where the marked part starts).")),
        "mcam.method.out" => Explain::new(tl!("Lines the clips up at their Out points (where the marked part ends).")),
        "mcam.method.timecode" => Explain::new(tl!("Lines the clips up by timecode, the clock recorded in each file.")),
        "mcam.method.marker" => Explain::new(tl!("Lines the clips up on their first marker, or on the marker with the name you type.")),
        "mcam.method.audio" => Explain::new(tl!("Lines the clips up by comparing their sound.")),
        "mcam.ignoreHours" => Explain::new(tl!("Compares only minutes, seconds and frames of the timecode, not the hours.")),
        "merge.removeVideoAudio" => Explain::new(tl!("Drops the sound recorded with the picture, so only the separate sound is used.")),
        "mcam.audio.camera1" => Explain::new(tl!("The sound always comes from the first camera.")),
        "mcam.audio.all" => Explain::new(tl!("Plays the sound of all cameras together.")),
        "mcam.audio.switch" => Explain::new(tl!("The sound changes together with the camera you show.")),
        "mcam.cameraNames.clip" => Explain::new(tl!("Names the cameras after their clips.")),
        "mcam.cameraNames.track" => Explain::new(tl!("Names the cameras Camera 1, Camera 2 and so on.")),
        "mcam.cameraNames.metadata" => {
            Explain::new(tl!("Names the cameras from the camera angle written in each file's information, or after the clip when there is none."))
        }
        "mcam.processedBin" => Explain::new(tl!("After making the clip, moves the source clips into a Processed Clips folder.")),
        "mcam.offset" | "sync.offset" => Explain::new(tl!("Moves every clip except the reference clip by this many frames after lining up.")),
        "merge.offset" => Explain::new(tl!("Moves the sound clips by this many frames after lining up.")),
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
        }
        "linkMedia.locate" => Explain::new(tl!("Lets you pick the missing file yourself on your computer.")),
        "linkMedia.offline" => {
            Explain::new(tl!("Leaves this clip without its file and saves that with the project, so you are not asked again. It shows as missing (offline)."))
        }
        "linkMedia.offlineAll" => {
            Explain::new(tl!("Closes this window and leaves all these files missing. It is saved with the project, so you are not asked again."))
        }
        "linkMedia.reload" => Explain::new(tl!("Looks again for the files in the places where they were.")),
        "makeOffline.deleteFiles.keep" => Explain::new(tl!("Only cuts the link to the files. They stay on your disk.")),
        "makeOffline.deleteFiles.delete" => Explain::new(tl!("When you press OK, also deletes the media files from your disk. This cannot be undone.")),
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
        "pm.destination.browse" => Explain::new(tl!("Lets you choose the folder for the new copy of the project.")),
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
        "projectDialog.snap" => Explain::new(tl!("Cards line up on an invisible grid when you move them.")),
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
        "newProject.location.browse" => Explain::new(tl!("Lets you choose the folder for the new project.")),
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
        "markers.scope.Sequence" => Explain::new(tl!("Lists the markers of the sequence in the timeline.")),
        "markers.scope.Source" => Explain::new(tl!("Lists the markers of the clip open in the Source monitor.")),
        "markers.manageColors" => Explain::new(tl!("Opens a window to add, change or remove your own marker colors.")),
        "markers.selectAll" => Explain::new(tl!("Selects all markers that are listed now.")),
        "markers.deleteSelected" => Explain::new(tl!("Deletes the selected markers. Undo brings them back.")).needs(tl!("Select a marker in the list first.")),
        "markers.bulkColor" => Explain::new(tl!("Lets you pick one color for all selected markers.")).needs(tl!("Select a marker in the list first.")),
        "levelSpeech.strength" => Explain::new(tl!("How much quiet and loud words inside each clip are brought closer together. 0 leaves them.")),
        "levelSpeech.replaceKeyframes" => Explain::new(tl!("Lets OK overwrite volume points over time (keyframes) that these clips already have.")),
        "plugins.reload" => Explain::new(tl!("Reads the plug-in folder again, so new or changed plug-ins appear.")),
        "plugins.openFolder" => Explain::new(tl!("Opens the folder where plug-ins are kept, on your computer.")).needs(tl!("This needs a plug-in folder.")),
        "tts.new" => Explain::new(tl!("Starts a new spoken text, instead of changing the selected one.")),
        "tts.language" => Explain::new(tl!("Chooses the language the computer voice speaks.")),
        "tts.voice" => Explain::new(tl!("Chooses which computer voice reads your text.")),
        "tts.pitch" => Explain::new(tl!("Makes the voice higher or lower.")),
        "tts.pace" => Explain::new(tl!("How fast the voice speaks. 1 is normal.")),
        "tts.advanced" => Explain::new(tl!("Shows or hides the voice height and speed settings.")),
        "tts.addPause" => Explain::new(tl!("Adds a [pause 1s] mark at the end of the text. Change the number for a longer or shorter silence.")),
        "tts.hearVoice" => Explain::new(tl!("Plays a short sample of the chosen voice.")).needs(tl!("Download the natural voices first.")),
        "tts.preview" => Explain::new(tl!("Reads your text aloud so you can check it. Nothing is added to the timeline."))
            .needs(tl!("Type text first; natural voices need a download.")),
        "tts.save" => Explain::new(tl!("Makes a sound clip of your text and adds it to the timeline, or updates the one you edit."))
            .needs(tl!("Type text and open a sequence.")),
        "tts.download" => Explain::new(tl!("Asks first, then downloads the natural voices once from the internet.")),
        "tts.download.confirm" => Explain::new(tl!("Starts downloading the natural voices to this computer.")),
        "systemInfo.copy" => Explain::new(tl!("Copies the text about your computer, so you can paste it in a message.")),
        "exportFrame.path.browse" => Explain::new(tl!("Lets you choose the folder for the saved picture.")),
        "exportFrame.import" => Explain::new(tl!("Also adds the saved picture to your project.")),
        "exportFrame.replace.ok" => {
            Explain::new(tl!("Saves the picture over the file that has the same name. The old file is lost and cannot be brought back."))
        }
        "exportFrame.depth.8" => Explain::new(tl!("Saves 8 bits per color, the normal choice with smaller files.")),
        "exportFrame.depth.16" => Explain::new(tl!("Saves 16 bits per color: finer colors, bigger file.")),
        "aafExport.audio.embedded" => Explain::new(tl!("Puts the sound inside the one exchange file.")),
        "aafExport.audio.separate" => Explain::new(tl!("Writes the sound as separate files next to the exchange file.")),
        "aafExport.audio.linked" => Explain::new(tl!("Does not copy the sound; the exchange file points to your original files.")),
        "aafExport.audioFormat.wav" => Explain::new(tl!("Writes the sound as WAV files.")),
        "aafExport.audioFormat.aiff" => Explain::new(tl!("Writes the sound as AIFF files.")),
        "aafExport.audioFormat.mxf" => Explain::new(tl!("Writes the sound as MXF files, a format for professional systems.")),
        "aafExport.trimAudio" => Explain::new(tl!("Exports only the used parts of each sound file, not the whole file.")),
        "aafExport.handles" => Explain::new(tl!("Extra frames kept before and after each used part, so it can be adjusted later.")),
        "aafExport.renderAudioEffects" => Explain::new(tl!("Bakes the sound effects of clips into the exported sound.")),
        "aafExport.breakoutToMono" => Explain::new(tl!("Splits stereo and surround sound into separate one-channel sounds.")),
        "aafExport.mixdownVideo" => Explain::new(tl!("Also renders the whole picture of the sequence into one video file.")),
        "omfExport.audio.embedded" => Explain::new(tl!("Puts the sound inside the one exchange file.")),
        "omfExport.audio.separate" => Explain::new(tl!("Writes the sound as separate files next to the exchange file.")),
        "omfExport.audioFormat.wav" => Explain::new(tl!("Writes the sound as WAV files.")),
        "omfExport.audioFormat.aiff" => Explain::new(tl!("Writes the sound as AIFF files.")),
        "omfExport.trimAudio" => Explain::new(tl!("Exports only the used parts of each sound file, not the whole file.")),
        "omfExport.handles" => Explain::new(tl!("Extra frames kept before and after each used part, so it can be adjusted later.")),
        "omfExport.renderAudioEffects" => Explain::new(tl!("Bakes the sound effects of clips into the exported sound.")),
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
        k if like("audioChannels.channel.*", k) => Explain::new(tl!("When ticked, the selected sound clips play this sound channel of their file.")),
        k if like("audioChannels.format.*", k) => {
            Explain::new(tl!("Chooses the kind of sound clips made from the file: mono, stereo, 5.1 surround, or adaptive (any number of channels)."))
        }
        k if like("aafExport.sampleRate.*", k) => Explain::new(tl!("Sets the sound samples per second of the exported sound.")),
        k if like("omfExport.sampleRate.*", k) => Explain::new(tl!("Sets the sound samples per second of the exported sound.")),
        k if like("deleteTracks.*.target", k) => Explain::new(tl!("Chooses which tracks OK deletes: all empty ones, or one track with everything on it.")),
        k if like("editCameras.enabled.*", k) => Explain::new(tl!("Shows or hides this camera in the multi-camera view.")),
        k if like("projectDialog.field.*", k) => Explain::new(tl!("Shows or hides this column in the Project panel.")),
        k if like("projectDialog.down.*", k) => Explain::new(tl!("Moves this column one place later in the Project panel.")),
        k if like("aafExport.bitDepth.*", k) => Explain::new(tl!("Sets the bits per sound sample. More bits keep quiet sounds cleaner.")),
        k if like("omfExport.bitDepth.*", k) => Explain::new(tl!("Sets the bits per sound sample. More bits keep quiet sounds cleaner.")),
        k if like("editMetadata.clear*", k) => Explain::new(tl!("When you press Apply, empties this information field on all selected items.")),
        k if like("projectDialog.up.*", k) => Explain::new(tl!("Moves this column one place earlier in the Project panel.")),
        k if like("plugins.*.enabled", k) => Explain::new(tl!("Turns this plug-in (add-on) on or off.")),
        k if like("proxies.preset.*", k) => Explain::new(tl!("Chooses the size and format of the proxies, small copies of your videos for smooth editing.")),
        k if like("palette.remove.*", k) => {
            Explain::new(tl!("Removes this color from your saved custom colors. Clips and markers that use it keep their color."))
        }
        k if like("markers.filter.*", k) => Explain::new(tl!("Shows or hides the markers of this color. No marker is deleted.")),
        k if like("plugins.*.reset", k) => {
            Explain::new(tl!("Puts the settings of this plug-in back to their first values.")).needs(tl!("Turn this plug-in on first."))
        }
        k if like("palette.edit.*", k) => {
            Explain::new(tl!("Lets you change this saved color and its name. Clips and markers that already use it keep their color."))
        }
        _ => return None,
    })
}

/// The color setup window.
fn color(key: &str) -> Option<Explain> {
    Some(match key {
        "colorDialog.space.auto" => Explain::new(tl!("Reads the colors of this footage the way the file itself says.")),
        "colorDialog.working.rec709" => Explain::new(tl!("The sequence works in normal video colors (SDR).")),
        "colorDialog.working.rec2100-hlg" | "colorDialog.working.rec2100-pq" => {
            Explain::new(tl!("The sequence works in HDR, with brighter highlights and more colors."))
        }
        "colorDialog.wideGamut" => Explain::new(tl!("Works with a wider range of colors inside the sequence.")),
        "colorDialog.autoToneMap" => Explain::new(tl!("Fits very bright HDR and camera log footage into normal video colors automatically.")),
        k if like("colorDialog.hlgSdr.*", k) => Explain::new(tl!("Chooses the method that turns HDR (very bright) video into normal video.")),
        k if like("colorDialog.space.*", k) => {
            Explain::new(tl!("Reads this footage as recorded in this color format. Use it when the file does not say it correctly."))
        }
        _ => return None,
    })
}

/// The Export page, quick export and the preset window.
fn export(key: &str) -> Option<Explain> {
    Some(match key {
        "export.destination.mediaFile" => Explain::new(tl!("Shows the settings for saving your video as a file on this computer.")),
        "export.preset" => Explain::new(tl!("Chooses a ready set of export settings. It replaces the settings below.")),
        "export.preset.more" => Explain::new(tl!("Opens the preset window, where you save, load or delete export settings.")),
        "export.format" => Explain::new(tl!("Chooses the kind of file to make, for example video, sound only or pictures.")),
        "export.location" | "export.location.browse" => Explain::new(tl!("Lets you choose the folder where the exported file is saved.")),
        "export.versionNumber" => {
            Explain::new(tl!("Adds a number to the file name, so an older export is not replaced.")).needs(tl!("Not used for picture sequences."))
        }
        "export.video.matchSize" => Explain::new(tl!("Uses the frame size of your sequence for the file.")),
        "export.video.matchRate" => Explain::new(tl!("Uses the frames per second of your sequence for the file.")),
        "export.video.alpha" => Explain::new(tl!("Also saves which parts of the picture are see-through, if the format can.")),
        "export.video.intraOnly" => Explain::new(tl!("Stores every frame whole. The file is bigger but easier to edit later.")),
        "export.video.level" => Explain::new(tl!("A limit of the video format that some players require. Leave it on automatic if unsure.")),
        "export.video.profile" => Explain::new(tl!("Chooses a variant of the video format. Higher ones look better but play on fewer devices.")),
        "export.video.bitrateMode" => Explain::new(tl!("Chooses how the data rate is set: constant, or changing with the picture.")),
        "export.video.fixedBitrate" => Explain::new(tl!("Changes from a rate that follows the frame size to one you type yourself.")),
        "export.video.keyframeOn" => Explain::new(tl!("Lets you set how often a whole frame is stored.")),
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
        "export.preview.first" => Explain::new(tl!("Jumps the export preview to the In point, the start of the exported part. Key: Shift+I.")),
        "export.preview.stepBack" => Explain::new(tl!("Moves the export preview back one frame.")),
        "export.preview.toggle" => Explain::new(tl!("Plays or pauses the export preview.")),
        "export.preview.stepForward" => Explain::new(tl!("Moves the export preview forward one frame.")),
        "export.preview.last" => Explain::new(tl!("Jumps the export preview to the end of the exported part.")),
        "export.preview.scrub" => Explain::new(tl!("Drag to move through the part you are exporting.")),
        "export.range" => Explain::new(tl!("Chooses which part is exported: the whole sequence, the marked part or your own range.")),
        "export.scaling" => Explain::new(tl!("Chooses what happens when the picture shape differs: fit with bars, fill or stretch.")),
        "export.sendToQueue" => Explain::new(tl!("Adds this export to the waiting list. It starts when you start the list.")),
        "export.button" => {
            Explain::new(tl!("Saves the video file now. A file with the same name is replaced without asking. While exporting, this button cancels it."))
        }
        "export.queue.start" => Explain::new(tl!("Starts the waiting exports, one after another.")),
        "export.queue.stop" => Explain::new(tl!("Stops starting new exports. The one running now still finishes.")),
        "export.queue.clear" => Explain::new(tl!("Removes finished, failed and cancelled jobs from the list. Your files stay.")),
        "quickExport.location" => Explain::new(tl!("Lets you choose the folder and name for the file.")),
        "quickExport.versionNumber" => {
            Explain::new(tl!("Adds a number to the file name, so an older export is not replaced.")).needs(tl!("Not used for picture sequences."))
        }
        "quickExport.go" => Explain::new(tl!("Exports the sequence now with the chosen settings. A file with the same name is replaced without asking.")),
        "presetManager.favoritesOnly" => Explain::new(tl!("Lists only the presets you marked with a star.")),
        "presetManager.import" => Explain::new(tl!("Loads export presets from a file on your computer. Your own presets with the same names are replaced.")),
        "presetManager.export" => Explain::new(tl!("Saves the selected preset to a file, to share or keep.")).needs(tl!("Select a preset first.")),
        "presetManager.delete" => {
            Explain::new(tl!("Deletes the selected preset of your own. This cannot be undone.")).needs(tl!("Select one of your own presets."))
        }
        "presetManager.save" => {
            Explain::new(tl!("Saves the current export settings as a preset. Your own preset with the same name is replaced.")).needs(tl!("Type a name first."))
        }
        k if like("export.queue.item.*.up", k) => Explain::new(tl!("Moves this export one place earlier in the list.")),
        k if like("export.queue.item.*.down", k) => Explain::new(tl!("Moves this export one place later in the list.")),
        k if like("export.queue.item.*.cancel", k) => Explain::new(tl!("Cancels this export.")),
        k if like("export.queue.item.*.remove", k) => Explain::new(tl!("Takes this job off the list. Files already saved stay.")),
        k if like("export.effects.*.position", k) => Explain::new(tl!("Chooses the place in the picture where this is drawn.")),
        k if like("export.queue.item.*.retry", k) => Explain::new(tl!("Starts this export again now. It works for failed, cancelled and finished exports.")),
        k if like("quickExport.preset.*", k) => Explain::new(tl!("Chooses this ready set of settings for the export.")),
        k if like("export.section.*", k) => Explain::new(tl!("Shows or hides this group of export settings.")),
        _ => return None,
    })
}

/// The Text panel: transcript, captions and graphics.
fn text(key: &str) -> Option<Explain> {
    Some(match key {
        "text.transcript.generate" => Explain::new(tl!("Listens to the sequence and writes out the spoken words with their times.")),
        "text.transcribing.cancel" => Explain::new(tl!("Stops writing out the speech.")),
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
        "text.captions.style.background" => Explain::new(tl!("Draws a colored box behind the caption text.")),
        "text.captions.style.outline" => Explain::new(tl!("Draws a line around each letter of the captions.")),
        "text.captions.style.color" => Explain::new(tl!("Chooses the text color of all captions on this track.")),
        "text.captions.style.outlineColor" => Explain::new(tl!("Chooses the color of the line around the letters.")),
        "speechModel.cancel" => Explain::new(tl!("Stops downloading the speech model.")),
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
            .needs(tl!("Select a line inside a take that has its video.")),
        "script.offscreen.toggle" => {
            Explain::new(tl!("Marks the selected lines of the take as spoken off camera, or removes that mark.")).needs(tl!("Select lines of a take first."))
        }
        "script.playTake" => Explain::new(tl!("Plays the selected take (one filmed attempt) in the Source monitor. Click again to stop."))
            .needs(tl!("Select a take that has its video.")),
        "script.recordMarks" => Explain::new(tl!("Plays the take; click its lines as they are spoken to set their times. Click again to stop."))
            .needs(tl!("Select a take that has its video.")),
        "script.settings" => Explain::new(tl!("Shows or hides settings for how the script looks.")),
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
        "shortcuts.undo" => Explain::new(tl!("Takes back your last shortcut change in this window.")).needs(tl!("Change a shortcut first.")),
        "shortcuts.redo" => Explain::new(tl!("Puts back the shortcut change you just undid.")).needs(tl!("Undo a change first.")),
        "shortcuts.resetAll" => Explain::new(tl!("Asks first, then puts every keyboard shortcut back to how it came.")),
        "shortcuts.delete" => Explain::new(tl!("Asks first, then deletes the chosen set of shortcuts.")).needs(tl!("Built-in sets cannot be deleted.")),
        "shortcuts.export" => Explain::new(tl!("Saves this set of shortcuts to a file.")),
        "shortcuts.import" => Explain::new(tl!("Loads a set of shortcuts from a file.")),
        "shortcuts.context" => Explain::new(tl!("Chooses in which panel the key you record will work.")),
        "shortcuts.mouse.assign.back" => {
            Explain::new(tl!("Makes the Back side button of the mouse run the selected command.")).needs(tl!("Select a command first."))
        }
        "shortcuts.mouse.assign.forward" => {
            Explain::new(tl!("Makes the Forward side button of the mouse run the selected command.")).needs(tl!("Select a command first."))
        }
        "shortcuts.mouse.resetAll" => Explain::new(tl!("Puts all mouse actions back to how they came.")).needs(tl!("Nothing has been changed yet.")),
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
        "settings.general.toolTipWait" => {
            Explain::new(tl!("How many seconds the pointer must rest before a longer explanation appears.")).needs(tl!("Turn on rich tool tips first."))
        }
        "settings.appearance.appearanceMode" => Explain::new(tl!("Chooses light, dark, or the same as your computer.")),
        "settings.appearance.accessibleContrast" => Explain::new(tl!("Makes text and controls stand out more from the background.")),
        "settings.appearance.highlightColor" => Explain::new(tl!("Chooses the color of selections and highlights.")),
        "settings.appearance.uiScale" => Explain::new(tl!("Makes all text and buttons of the app bigger or smaller.")),
        "settings.appearance.animations" => Explain::new(tl!("Zooming, scrolling and menus move smoothly instead of jumping.")),
        "settings.audio.automatchTime" => Explain::new(tl!("How long a mixer slider takes to return to the earlier level after you let it go.")),
        "settings.audio.mixdownType" => Explain::new(tl!("Chooses which speakers of 5.1 surround sound are kept when it plays in stereo.")),
        "settings.audio.largeVolumeAdjustment" => Explain::new(tl!("How many dB the volume changes with the large volume step.")),
        "settings.audio.scrubAudio" => Explain::new(tl!("Plays short bits of sound while you drag through the video.")),
        "settings.audio.timeUnitsInSource" => Explain::new(tl!("Shows times in the Source monitor in fine sound units instead of frames.")),
        "settings.audio.maintainPitchShuttling" => Explain::new(tl!("Keeps voices at normal height when you play faster or slower.")),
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
        "settings.labelPresets.save" => Explain::new(tl!("Saves the current label names and colors as a new preset file right away.")),
        "settings.labelPresets.import" => Explain::new(tl!("Adds a set of label names and colors from a file and shows it here. Press OK to use it.")),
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
        "settings.timeline.videoTransitionUnit" | "settings.timeline.audioTransitionUnit" | "settings.timeline.stillImageUnit" => {
            Explain::new(tl!("Chooses whether this default length is counted in frames or seconds."))
        }
        "settings.timeline.showEffectControls" => Explain::new(tl!("Opens the Effect Controls panel when you click a clip or transition.")),
        "settings.timeline.hideKeyframes" => Explain::new(tl!("Chooses how far you can zoom out before the keyframe points on clips are hidden.")),
        "settings.timeline.motionBlurOnKeyframes" => Explain::new(tl!("Clips you animate get motion blur, a smear that makes movement look natural.")),
        "settings.timeline.rippleDeleteClipUnderPlayhead" => {
            Explain::new(tl!("With nothing selected, Ripple Delete removes the clip at the current time and closes the gap."))
        }
        "settings.timeline.snapPlayhead" => Explain::new(tl!("With Snap on, the current time line jumps to cuts and markers when dragged.")),
        "settings.timeline.returnToBeginning" => Explain::new(tl!("Pressing Play at the end starts again from the beginning.")),
        "settings.timeline.playAfterRendering" => Explain::new(tl!("Starts playing when preview rendering finishes.")),
        "settings.timeline.clipMismatchWarning" => Explain::new(tl!("Asks you when the first clip does not match the sequence settings.")),
        "settings.timeline.restoreOpenSequences" => Explain::new(tl!("Opens the same sequences again when you open a project.")),
        "settings.timeline.dropImportToTimeline" => Explain::new(tl!("A file dropped on the timeline is placed there, not only imported.")),
        "settings.timeline.selectionFollowsPlayhead" => Explain::new(tl!("Selects the clip under the current time automatically.")),
        "settings.trim.selectionToolRollRipple" => Explain::new(tl!("The Selection tool can move cuts (roll and ripple trim) without holding a key.")),
        "settings.trim.playheadDeterminesLoop" => Explain::new(tl!("In trim view, looping playback starts from where the current time is.")),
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
        "audioGain.set.value" => Explain::new(tl!("The number of dB (a unit of loudness) used by Set Gain to. Type it or drag.")),
        "audioGain.adjust.value" => Explain::new(tl!("How many dB (a unit of loudness) are added to each gain. A minus number makes them quieter.")),
        "audioGain.normalizeMax.value" => {
            Explain::new(tl!("The level in dB that the loudest moment of all selected clips should reach. 0 is the highest possible."))
        }
        "audioGain.normalizeAll.value" => Explain::new(tl!("The level in dB that the loudest moment of every clip should reach. 0 is the highest possible.")),
        "colorMatte.width" => Explain::new(tl!("How wide the new single color picture is, in pixels (picture dots).")),
        "colorMatte.height" => Explain::new(tl!("How high the new single color picture is, in pixels (picture dots).")),
        "export.video.aspect" => Explain::new(tl!("Chooses the shape of each pixel (picture dot) in the exported file. Square is usual.")),
        "export.video.fieldOrder" => Explain::new(tl!("How each frame is drawn in the file. Only Progressive, the whole picture at once, can be chosen now.")),
        "levelSpeech.preset" => Explain::new(tl!("Chooses saved Level Speech settings and fills them in below.")),
        "levelSpeech.presets.save" => Explain::new(tl!("Asks for a name, then saves the settings below as a new preset to use again.")),
        "levelSpeech.target" => Explain::new(tl!("The loudness speech is brought to, in LUFS (a unit of how loud it seems). A higher number is louder.")),
        "makeSubclip.startFrame" => Explain::new(tl!("Where the part kept in the new subclip (a shorter piece of the clip) starts, counted in frames.")),
        "makeSubclip.endFrame" => Explain::new(tl!("Where the part kept in the new subclip (a shorter piece of the clip) ends, counted in frames.")),
        "normalizeMix.db" => Explain::new(tl!("The level in dB that the loudest moment of the whole mix should reach. 0 is the highest possible.")),
        "offlineFile.fps" => Explain::new(tl!("Frames per second of the placeholder for the missing file.")),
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
        "shortcuts.rename" => Explain::new(tl!("Gives the current set of shortcuts a new name.")).needs(tl!("Built-in sets cannot be renamed.")),
        "shortcuts.save" => Explain::new(tl!("Saves your changes in the current set. For a built-in set, it asks for a name for a new one."))
            .needs(tl!("Change a shortcut first.")),
        "shortcuts.revert" => Explain::new(tl!("Puts back the keys saved in this set and drops your unsaved changes. Undo brings them back."))
            .needs(tl!("Change a shortcut first.")),
        "shortcuts.keyboard" => Explain::new(tl!("Shows or hides the drawing of the keyboard, which shows what each key does.")),
        "shortcuts.searchKey" => Explain::new(tl!("Click, then press keys: the list shows only the commands that use those keys.")),
        k if like("shortcuts.row.*.add", k) => {
            Explain::new(tl!("Click, then press the keys you want for this command. Keys another command uses move to this one."))
        }
        k if like("shortcuts.row.*.restore", k) => {
            Explain::new(tl!("Gives this command back the keys it came with. Undo in this window takes it back.")).needs(tl!("Change its keys first."))
        }
        "settings.appearance.mode" => Explain::new(tl!("Chooses a light look, a dark look, or the same as your computer.")),
        "settings.appearance.contrast" => Explain::new(tl!("Chooses how strongly text and controls stand out, or follows your computer.")),
        "settings.appearance.motion" => Explain::new(tl!("Chooses whether menus and panels move smoothly or change at once, or follows your computer.")),
        k if like("settings.appearance.theme.light.*", k) => {
            Explain::new(tl!("Uses these colors for the app when it is light. Press OK to keep it. Right-click for favorites."))
        }
        k if like("settings.appearance.theme.dark.*", k) => {
            Explain::new(tl!("Uses these colors for the app when it is dark. Press OK to keep it. Right-click for favorites."))
        }
        "settings.labelPresets.list" => Explain::new(tl!("Chooses a saved set of label names and colors. Press OK to use it.")),
        "settings.audio.minimumTimeMs" => Explain::new(tl!("The shortest time between two saved volume or pan points, when the choice above is on.")),
        "settings.audio.sourceVolume" => Explain::new(tl!("How loud the Source monitor plays every clip, in dB. It is only for listening, not the clips.")),
        "settings.audioHardware.mapLeft" => Explain::new(tl!("The number of the output on your sound device that gets the left channel. 0 is the first.")),
        "settings.audioHardware.mapRight" => Explain::new(tl!("The number of the output on your sound device that gets the right channel. 0 is the first.")),
        "settings.autoSave.intervalMinutes" => Explain::new(tl!("How many minutes pass between two backup copies of your project.")),
        "settings.autoSave.maxVersions" => Explain::new(tl!("How many backup copies are kept. When there are more, the oldest ones are deleted.")),
        "settings.autoSave.recoveryIntervalSeconds" => {
            Explain::new(tl!("The most seconds your unsaved changes can be missing from the recovery copy used after a crash."))
        }
        "settings.media.growingRefreshSeconds" => Explain::new(tl!("How often FilmCraft looks at files that are still being recorded, in seconds.")),
        "settings.mediaCache.olderThanDays" => Explain::new(tl!("Cache files (temporary files the app can make again) older than this many days are deleted.")),
        "settings.mediaCache.maxSizeGb" => Explain::new(tl!("When the cache (temporary files the app can make again) is bigger than this, the oldest go.")),
        "settings.memory.frameCacheMb" => Explain::new(tl!("How much memory, in MB, keeps pictures ready for the monitors and thumbnails.")),
        "settings.memory.ramReservedGb" => Explain::new(tl!("Not working yet: FilmCraft saves this number, but it changes nothing.")),
        "settings.playback.prerollSeconds" => Explain::new(tl!("How many seconds play before the spot you check, for example with Play Around.")),
        "settings.playback.postrollSeconds" => Explain::new(tl!("How many seconds play after the spot you check, for example with Play Around.")),
        "settings.playback.startWaitSeconds" => Explain::new(tl!("The longest time playback waits for pictures to be ready before it starts.")),
        "settings.playback.linedScriptPrerollSeconds" => {
            Explain::new(tl!("How many seconds play before a marked line when you jump to it from the Script panel."))
        }
        "settings.playback.stepManyFrames" => Explain::new(tl!("How many frames the playhead jumps with Shift and the Left or Right arrow key.")),
        "settings.timeline.videoTransitionDuration" => Explain::new(tl!("How long a new picture transition (the change between two clips) is.")),
        "settings.timeline.audioTransitionDuration" => Explain::new(tl!("How long a new sound transition (the change between two clips) is.")),
        "settings.timeline.stillImageDuration" => Explain::new(tl!("How long a still picture is when you put it on the Timeline.")),
        "settings.timeline.motionBlurAngle" => {
            Explain::new(tl!("How strong the motion blur (smear of moving things) is, in degrees. A higher number smears more."))
        }
        "settings.trim.largeTrimOffset" => Explain::new(tl!("How many frames the big trim buttons move a cut at once.")),
        _ => return None,
    })
}
