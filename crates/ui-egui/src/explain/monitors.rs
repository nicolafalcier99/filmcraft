//! The Source, Program and Reference monitors, their button bars, the source volume, multicam and trimming views.

use super::{Explain, like};

/// The explanation of the button keyed or commanded `key`.
pub(super) fn explain(key: &str) -> Option<Explain> {
    controls(key).or_else(|| transport(key)).or_else(|| trim_and_cameras(key)).or_else(|| dialogs(key))
}

/// The row under a monitor's picture, the Reference and comparison views, and the Source volume and drag buttons.
fn controls(key: &str) -> Option<Explain> {
    Some(match key {
        "program.zoom" | "source.zoom" => Explain::new(tl!(
            "Sets how large the picture is. Fit, or a mouse wheel click here, shows all of it, centered. Hold the wheel on the picture and drag to move it."
        )),
        "program.resolution" | "source.resolution" => {
            Explain::new(tl!("Sets how sharp the picture is while playing. A lower value plays more smoothly on a slow computer. Export is not changed."))
        }
        "program.settings" | "source.settings" => {
            Explain::new(tl!("Opens the view choices of this monitor, such as color channels, resolution, guides, safe margins and looping."))
        }
        "program.timecode" | "source.timecode" => Explain::new(tl!(
            "The current time. Click to type a time, or drag sideways to move (Shift: 10 frames a step). Right-click changes the time format."
        )),
        "program.scrubBar" => Explain::new(tl!("Click or drag to move through the sequence. Drag an end of the marked range to change its In or Out point.")),
        "program.playhead" => Explain::new(tl!("The line at the current time. Drag it to move through the sequence.")),
        "source.playhead" => Explain::new(tl!("The line at the current time. Drag it to move through this clip.")),
        "program.range.in" | "source.range.in" => Explain::new(tl!("Drag to move the In point, where the marked part starts.")),
        "program.range.out" | "source.range.out" => Explain::new(tl!("Drag to move the Out point, where the marked part ends.")),
        "program.range.body" | "source.range.body" => Explain::new(tl!("Drag to move the whole marked part, its In and Out points together.")),
        k if like("program.layer.*.anchor", k) => {
            Explain::new(tl!("Drag to move the point that this layer turns and grows around. The layer stays where it is."))
        }
        k if like("program.layer.*.corner.*", k) => Explain::new(tl!("Drag to make all four corners of this rectangle rounder or sharper.")),
        k if like("program.layer.*.handle.*", k) => {
            Explain::new(tl!("Drag to change the size of this layer. In a text box the letters keep their size and the lines break anew."))
        }
        "program.transform.anchor" => Explain::new(tl!("Drag to move the point that the picture turns and grows around. The picture stays where it is.")),
        k if like("program.transform.handle.*", k) => Explain::new(tl!("Drag to make the picture of the clip bigger or smaller.")),
        k if like("program.cornerPin.handle.*", k) => Explain::new(tl!("Drag to move this corner of the picture. The other corners stay.")),
        "source.scrubBar" => Explain::new(tl!("Click or drag to move through this clip. Drag an end of the marked range to change its In or Out point.")),

        "reference.display" => Explain::new(tl!("Chooses what this monitor shows: the picture, or video scopes, which are graphs of brightness and color.")),
        "reference.stepBack" => Explain::new(tl!("Shows the frame before, in this monitor only. This turns Gang to Program off.")),
        "reference.stepForward" => Explain::new(tl!("Shows the next frame, in this monitor only. This turns Gang to Program off.")),
        "reference.matchPlayhead" => Explain::new(tl!("Jumps once to the frame the Program monitor shows now. This turns Gang to Program off.")),
        "reference.gang" => {
            Explain::new(tl!("When on, this monitor always shows the same frame as the Program monitor. Turn it off to keep one frame here to compare."))
        }
        "program.compare.prev" => Explain::new(tl!("Moves the reference picture, the one you compare with, one frame back.")),
        "program.compare.next" => Explain::new(tl!("Moves the reference picture, the one you compare with, one frame forward.")),
        "program.compare.set" => Explain::new(tl!("Makes the frame at the current time the reference picture to compare with.")),

        "source.volume" => Explain::new(tl!(
            "Sets how loud clips play here, for listening only. Drag it, or click it and press the arrow keys. A click of the mouse wheel sets 0 dB (unchanged)."
        )),
        "source.volume.value" => {
            Explain::new(tl!("The Source monitor's volume in decibels (dB). Type a number or drag. It does not change your sequence or export."))
        }
        "source.drag.video" => Explain::new(if cfg!(target_os = "macos") {
            tl!("Drag to add only the marked picture to the Timeline. It replaces what is there; with Cmd held, later clips move right instead.")
        } else {
            tl!("Drag to add only the marked picture to the Timeline. It replaces what is there; with Ctrl held, later clips move right instead.")
        })
        .needs(tl!("Open a clip with video.")),
        "source.drag.audio" => Explain::new(if cfg!(target_os = "macos") {
            tl!("Drag to add only the marked sound to the Timeline. It replaces what is there; with Cmd held, later clips move right instead.")
        } else {
            tl!("Drag to add only the marked sound to the Timeline. It replaces what is there; with Ctrl held, later clips move right instead.")
        })
        .needs(tl!("Open a clip with sound.")),
        "source.drag.both" => Explain::new(if cfg!(target_os = "macos") {
            tl!("Drag the marked picture and sound to the Timeline. They replace what is there; with Cmd held, later clips move right instead.")
        } else {
            tl!("Drag the marked picture and sound to the Timeline. They replace what is there; with Ctrl held, later clips move right instead.")
        })
        .needs(tl!("Open a clip with both.")),
        _ => return None,
    })
}

/// The transport rows under the Program and Source monitors.
fn transport(key: &str) -> Option<Explain> {
    Some(match key {
        "program.transport.editor" | "source.transport.editor" => Explain::new(tl!("Opens a list where you choose which buttons show under this picture.")),
        "program.transport.editor.reset" | "source.transport.editor.reset" => Explain::new(tl!("Puts back the standard set of buttons under this picture.")),
        key if like("program.transport.editor.*", key) || like("source.transport.editor.*", key) => {
            Explain::new(tl!("Shows or hides this button in the row under the picture."))
        }
        "program.transport.more" | "source.transport.more" => Explain::new(tl!("Shows the buttons that do not fit in this narrow row.")),
        "program.transport.markers.add" => {
            Explain::new(tl!("Adds a marker (a note on the time ruler) to the sequence at the current time. If one is there already, it opens it."))
        }
        "source.transport.markers.add" => {
            Explain::new(tl!("Adds a marker (a note on the time ruler) to this clip at the current time. If one is there already, it opens it."))
        }
        "program.transport.markers.markIn" => Explain::new(tl!("Sets the In point, where the marked part of the sequence starts, at the current time.")),
        "program.transport.markers.markOut" => Explain::new(tl!("Sets the Out point, where the marked part of the sequence ends, at the current time.")),
        "source.transport.src.markIn" => Explain::new(tl!("Sets the In point, where the part of this clip you want to use starts, at the current time.")),
        "source.transport.src.markOut" => Explain::new(tl!("Sets the Out point, where the part of this clip you want to use ends, at the current time.")),
        "source.transport.markers.clearInOut" => Explain::new(tl!("Removes the In and Out points of this clip, so the whole clip is used again.")),
        "program.transport.markers.goToIn" => Explain::new(tl!("Jumps to the In point of the sequence, or to its start if none is set.")),
        "program.transport.markers.goToOut" => Explain::new(tl!("Jumps to the Out point of the sequence, or to its end if none is set.")),
        "source.transport.src.goIn" => Explain::new(tl!("Jumps to the In point of this clip, or to its start if none is set.")),
        "source.transport.src.goOut" => Explain::new(tl!("Jumps to the Out point of this clip, or to its end if none is set.")),
        "program.transport.playback.toggle" => {
            Explain::new(tl!("Plays the sequence from the current time. Click again to stop. While you trim a cut, it plays around that cut again and again."))
        }
        "source.transport.source.playback.toggle" => Explain::new(tl!(
            "Plays this clip from the current time. Click again to stop. After a click in this monitor, the playback keys (J, K, L by default) control this clip."
        )),
        "program.transport.playhead.stepBack" => Explain::new(tl!("Moves the current time of the sequence one frame (one still picture) back.")),
        "program.transport.playhead.stepForward" => Explain::new(tl!("Moves the current time of the sequence one frame (one still picture) forward.")),
        "source.transport.src.stepBack" => Explain::new(tl!(
            "Moves the current time of this clip one frame (one still picture) back. The Left arrow key does too, after a click on the picture or sound wave."
        )),
        "source.transport.src.stepFwd" => Explain::new(tl!(
            "Moves the current time of this clip one frame (one still picture) forward. The Right arrow key does too, after a click on the picture or sound wave."
        )),
        "program.transport.playhead.prevEdit" => Explain::new(tl!("Jumps back to the previous cut or clip edge on the targeted (chosen) tracks.")),
        "program.transport.playhead.nextEdit" => Explain::new(tl!("Jumps forward to the next cut or clip edge on the targeted (chosen) tracks.")),
        "program.transport.sequence.lift" => Explain::new(tl!(
            "Removes the marked part (In to Out) on the targeted (chosen) tracks and leaves a gap. It is copied, so you can paste it. Mark In or Out first."
        )),
        "program.transport.sequence.extract" => Explain::new(tl!(
            "Removes the part from In to Out on targeted (chosen) and sync-locked tracks and closes the gap. Only the targeted part is copied. Mark In or Out first."
        )),
        "source.transport.source.insert" => Explain::new(tl!(
            "Adds the marked part of this clip at the sequence's In or Out point, or at the current time if neither is set. Later clips move right."
        )),
        "source.transport.source.overwrite" => Explain::new(tl!(
            "Adds the marked part of this clip at the sequence's In or Out point, or at the current time if neither is set. It replaces what is there."
        )),
        "program.transport.exportFrame" | "source.transport.exportFrame" => {
            Explain::new(tl!("Saves the picture at the current time as an image file. A window opens to choose its name, format and folder."))
        }
        "program.transport.media.toggleProxies" | "source.transport.media.toggleProxies" => Explain::new(tl!(
            "Turns proxies on or off in the whole app. They are small copies of your videos that play more smoothly. Export still uses the full files."
        )),
        "program.transport.playback.loop" => {
            Explain::new(tl!("Turns looping on or off. When on, playback repeats the part from In to Out, or the whole sequence."))
        }
        _ => return None,
    })
}

/// The Trim Monitor and the Multi-Camera view.
fn trim_and_cameras(key: &str) -> Option<Explain> {
    Some(match key {
        "trimMonitor.playAround" => Explain::new(tl!("Plays the video around the selected cut again and again, so you can check it. Click again to stop.")),
        "trimMonitor.backward" => {
            Explain::new(tl!("Trims each selected cut one frame earlier (to the left). A ripple trim also moves later clips, so no gap is left."))
        }
        "trimMonitor.forward" => {
            Explain::new(tl!("Trims each selected cut one frame later (to the right). A ripple trim also moves later clips, so nothing is replaced."))
        }
        "trimMonitor.backwardMany" => {
            Explain::new(tl!("Trims each selected cut earlier by the number of frames shown on the button. A ripple trim also moves later clips."))
        }
        "trimMonitor.forwardMany" => {
            Explain::new(tl!("Trims each selected cut later by the number of frames shown on the button. A ripple trim also moves later clips."))
        }
        "trimMonitor.applyTransition" => {
            Explain::new(tl!("Adds the default transition (an effect from one clip to the next, such as a fade) at each selected cut."))
        }
        "trimMonitor.exit" => Explain::new(tl!("Leaves trim mode and unselects the cuts. Changes you already made stay.")),
        "program.multicam.record" => {
            Explain::new(tl!("When on, the camera changes you click while the sequence plays are recorded as cuts. Click again to turn it off."))
        }
        "program.multicam.pagePrev" => Explain::new(tl!("Shows the previous page of cameras.")),
        "program.multicam.pageNext" => Explain::new(tl!("Shows the next page of cameras.")),
        key if like("program.multicam.angle.*", key) => {
            Explain::new(tl!("Switches the clip at the current time to this camera; while recording, cuts to it. Ctrl or Cmd-click never changes the sound."))
        }
        _ => return None,
    })
}

/// The guide dialogs and the Synchronize, Merge Clips, Create Multi-Camera and Edit Cameras dialogs.
fn dialogs(key: &str) -> Option<Explain> {
    Some(match key {
        "guides.add.horizontal" => Explain::new(tl!("Makes the new guide, a helper line over the picture, run from left to right.")),
        "guides.add.vertical" => Explain::new(tl!("Makes the new guide, a helper line over the picture, run from top to bottom.")),
        "guides.add.position" => Explain::new(tl!("Where the new guide goes, in pixels from the top edge (horizontal) or the left edge (vertical).")),
        "guides.manage.apply" => {
            Explain::new(tl!("Replaces all guides on this monitor with the saved set you picked. This cannot be undone.")).needs(tl!("Pick a saved set first."))
        }
        "guides.manage.delete" => {
            Explain::new(tl!("Deletes the saved set of guides you picked, at once. This cannot be undone.")).needs(tl!("Pick a saved set first."))
        }

        "sync.ok" => {
            Explain::new(tl!("Moves the selected clips so that they line up as chosen above. A clip that moves replaces what it lands on. Undo takes it back."))
        }
        "sync.method.in" => Explain::new(tl!("Lines up the starts of the selected clips on the Timeline. A clip that moves replaces what it lands on.")),
        "sync.method.out" => Explain::new(tl!("Lines up the ends of the selected clips on the Timeline. A clip that moves replaces what it lands on.")),
        "sync.method.timecode" => {
            Explain::new(tl!("Lines up the selected clips by timecode, the time the camera saved in each file. A clip that moves replaces what it lands on."))
        }
        "sync.method.marker" => Explain::new(tl!(
            "Lines up the selected clips at a marker (a note on one moment). Each clip needs one. A clip that moves replaces what it lands on."
        )),
        "sync.method.audio" => Explain::new(tl!(
            "Lines up the selected clips by their sound. A clip that does not match stays where it is; one that moves replaces what it lands on."
        )),
        "merge.method.in" | "mcam.method.in" => Explain::new(tl!("Lines up the clips at their In points, or at their starts if none is set.")),
        "merge.method.out" | "mcam.method.out" => Explain::new(tl!("Lines up the clips at their Out points, or at their ends if none is set.")),
        "merge.method.timecode" | "mcam.method.timecode" => Explain::new(tl!("Lines up the clips by timecode, the time the camera saved in each file.")),
        "merge.method.marker" | "mcam.method.marker" => {
            Explain::new(tl!("Lines up the clips at a marker (a note on one moment). Each clip needs one: the first is used, or the one you name here."))
        }
        "merge.method.audio" | "mcam.method.audio" => {
            Explain::new(tl!("Lines up the clips by comparing their sound. A poor match is used too, so check the result."))
        }
        "sync.ignoreHours" | "merge.ignoreHours" | "mcam.ignoreHours" => {
            Explain::new(tl!("Compares timecode without the hour number, for cameras whose clocks differ by whole hours.")).needs(tl!("Choose Timecode first."))
        }
        "sync.offset" => {
            Explain::new(tl!("Moves every clip but the reference clip (the one that stays) later by this many frames. A minus number moves them earlier."))
        }
        "merge.offset" => {
            Explain::new(tl!("Moves the added sound later by this many frames, to correct a delay you know about. A minus number moves it earlier."))
        }
        "mcam.offset" => {
            Explain::new(tl!("Moves every clip but the first camera later by this many frames, to correct a known delay. A minus number moves them earlier."))
        }
        "merge.removeVideoAudio" => {
            Explain::new(tl!("Leaves the video clip's own sound out of the merged clip, so only the added audio plays. The original clip stays as it is."))
        }
        "mcam.audio.camera1" => {
            Explain::new(tl!("The new sequence keeps the sound of the first camera, whichever camera is shown. Sound-only files always play."))
        }
        "mcam.audio.all" => Explain::new(tl!("The new sequence plays the sound of all cameras together.")),
        "mcam.audio.switch" => {
            Explain::new(tl!("The sound can change with the camera you show. For that, also turn on Multi-Camera Audio Follows Video in the Program monitor."))
        }
        "mcam.cameraNames.clip" => Explain::new(tl!("Names each camera after its clip.")),
        "mcam.cameraNames.track" => Explain::new(tl!("Names the cameras Camera 1, Camera 2 and so on.")),
        "mcam.cameraNames.metadata" => {
            Explain::new(tl!("Names and orders cameras by the Camera Angle information saved with each clip. Without it, the clip name is used."))
        }
        "mcam.processedBin" => Explain::new(tl!("Moves the clips you use into a bin (folder) called Processed Clips in the Project panel.")),
        key if like("editCameras.enabled.*", key) => Explain::new(tl!("Shows or hides this camera in the Multi-Camera view. Takes effect when you press OK.")),
        _ => return None,
    })
}
