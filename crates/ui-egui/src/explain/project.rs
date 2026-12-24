//! The header, Home, workspaces, the Tools panel, the Project panel and bins, the Effects panel, Libraries and every
//! other browsing panel.

use filmcraft_engine::media_browser::ALL_COLUMNS;

use super::{Explain, like};

/// The explanation of the button keyed or commanded `key`.
pub(super) fn explain(key: &str) -> Option<Explain> {
    more_buttons(key)
        .or_else(|| bin(key).or_else(|| header(key)).or_else(|| home(key)).or_else(|| tool(key)).or_else(|| browsing(key)).or_else(|| dialogs(key)))
}

/// The Project panel's buttons, under `project.` or a bin panel's `projectBin.<n>.`.
fn bin(key: &str) -> Option<Explain> {
    let tail = match key.strip_prefix("projectBin.") {
        Some(rest) => rest.split_once('.')?.1,
        None => key.strip_prefix("project.")?,
    };
    Some(match tail {
        "button.file.newBin" => Explain::new(tl!("Makes a new bin, which is a folder, inside the folder shown here.")),
        "button.project.delete" => Explain::new(tl!(
            "Takes the selected items or whole bins out of the project, not off your disk. Their clips in sequences go or show as missing. Undo works."
        ))
        .needs(tl!("Select one first.")),
        "button.clip.automateToSequence" => Explain::new(tl!("Opens a window to add the selected clips to the sequence, one after another."))
            .needs(tl!("Open a sequence and select clips here first.")),
        "button.find" => Explain::new(tl!("Opens Find, to search for clips and markers by name or other details.")),
        "button.new-item" => {
            Explain::new(tl!("Opens a list of new things to make, such as a sequence or a color. Drop clips here to make a sequence from them."))
        }
        "view.List" => Explain::new(tl!("Shows the items as a list with columns of details.")),
        "view.Icon" => Explain::new(tl!("Shows the items as small pictures in a grid.")),
        "view.Freeform" => Explain::new(tl!("Shows the items as pictures that you can drag anywhere and arrange as you like.")),
        "sortIcons" => {
            Explain::new(tl!("Chooses the order of the pictures in the grid, for example by name or by duration. Pictures in the Freeform view do not move."))
        }
        "iconSize" => Explain::new(tl!("Drag to make the pictures of the items bigger or smaller.")),
        "up" => Explain::new(tl!("Goes to the folder that holds the one shown now.")).needs(tl!("You are already in the top folder.")),
        "back" => Explain::new(tl!("Goes back to the folder that was shown before.")),
        rest if like("list.header.*", rest) => Explain::new(tl!("Sorts the list by this column. Click again to reverse the order.")),
        rest if like("breadcrumb.*", rest) => Explain::new(tl!("Goes to this folder.")),
        _ => return None,
    })
}

/// The header bar.
fn header(key: &str) -> Option<Explain> {
    Some(match key {
        "header.home" => Explain::new(tl!("Opens the Home page, where you start a new project or open one.")),
        "header.mode.import" => Explain::new(tl!("Opens the Import page, where you add files to the project.")).needs(tl!("Open or create a project first.")),
        "header.mode.edit" => {
            Explain::new(tl!("Opens the editing page, with the timeline, monitors and panels.")).needs(tl!("Open or create a project first."))
        }
        "header.mode.export" => {
            Explain::new(tl!("Stops playback and opens the Export page, where you save your video as a file.")).needs(tl!("Open or create a project first."))
        }
        "header.discord" => Explain::new(tl!("Opens the invite to the ArtCraft Discord, a chat where you can get help and talk to others.")),
        "header.workspaceName" => Explain::new(tl!("Opens the list of workspaces, which are saved panel layouts, to switch, save or edit them.")),
        "header.workspaces.reset" | "window.workspace.reset" => {
            Explain::new(tl!("Puts the panels back as this workspace was last saved. Your unsaved panel changes are lost."))
        }
        "header.workspaces.saveChanges" | "window.workspace.saveChanges" => {
            Explain::new(tl!("Saves the current panel layout over this workspace. The old saved layout is replaced."))
        }
        "header.workspaces.saveAs" | "window.workspace.saveAs" => Explain::new(tl!("Saves the current panel layout as a new workspace.")),
        "header.workspaces.edit" | "window.workspace.edit" => Explain::new(tl!("Opens a window to rename or delete your workspaces.")),
        "header.appearance" => Explain::new(tl!("Switches between light, dark and following your computer. Right-click to choose from the list.")),
        "header.quickExport" => {
            Explain::new(tl!("Opens a small window to save the sequence as a video file with a few choices.")).needs(tl!("Open or create a project first."))
        }
        "header.notifications" => Explain::new(tl!("Opens the Export page, where the export jobs are listed.")),
        "header.search" => {
            Explain::new(tl!("Opens the Effects panel, where you can search for effects and transitions.")).needs(tl!("Open or create a project first."))
        }
        "header.volume" => Explain::new(tl!("Opens the Audio Track Mixer, where you set the volume of each track and of the whole sound."))
            .needs(tl!("Open or create a project first.")),
        "header.fullscreen" => Explain::new(tl!("Makes the window fill the whole screen. Click again to go back.")),
        _ => return None,
    })
}

/// The Home and Import pages.
fn home(key: &str) -> Option<Explain> {
    Some(match key {
        "home.file.newProject" => {
            Explain::new(tl!("Opens a window to name a new, empty project. It replaces the project open now, and asks first if that has unsaved changes."))
        }
        "home.file.open" => {
            Explain::new(tl!("Lets you choose a project file to open. It replaces the project open now, and asks first if that has unsaved changes."))
        }
        "home.file.openDemoProject" => {
            Explain::new(tl!("Opens a ready-made example to try the editor. It replaces the project open now, and asks first if that has unsaved changes."))
        }
        "home.hideDemoProject" => Explain::new(tl!("Removes the Demo project card from this page. You can still open the demo from File, New.")),
        "home.close" | "home.recent.close" => Explain::new(tl!("Closes the open project. It asks first if there are unsaved changes.")),
        key if like("home.recentRemove.*", key) => Explain::new(tl!("Takes this project off the list of recent files. The project file is not deleted.")),
        "home.link.discord" => Explain::new(tl!("Opens the invite to the ArtCraft Discord, a chat where you can get help.")),
        "home.link.website" => Explain::new(tl!("Opens the ArtCraft website in your web browser.")),
        "home.link.appPage" => Explain::new(tl!("Opens the web page about this app in your web browser.")),
        "home.link.github" => Explain::new(tl!("Opens the page with this app's source code in your web browser.")),
        "import.file.import" => Explain::new(tl!("Lets you choose video, sound or picture files and adds them to the project.")),
        "import.file.importDemoFootage" => Explain::new(tl!("Adds six example clips with sound to the project, to try things out.")),
        "import.file.newBarsAndTone" => Explain::new(tl!("Adds a test picture of color bars with a steady tone, used to check color and sound.")),
        _ => return None,
    })
}

/// The Tools panel. A slot shows the tool of its group that was used last.
fn tool(key: &str) -> Option<Explain> {
    Some(match key {
        "tools.Selection" => {
            Explain::new(tl!("Click a clip to select it. Drag it to move it; it covers clips it lands on. Drag an end to make it shorter or longer."))
        }
        "tools.TrackSelectForward" => Explain::new(tl!(
            "Selects all clips from where you click to the right, on all tracks that are not locked. Shift-click: one track only. Hold for more tools."
        )),
        "tools.TrackSelectBackward" => Explain::new(tl!(
            "Selects all clips from where you click to the left, on all tracks that are not locked. Shift-click: one track only. Hold for more tools."
        )),
        "tools.Ripple" => Explain::new(tl!("Drag the edge of a clip to shorten or lengthen it. Later clips move, so no gap is left. Hold for more tools.")),
        "tools.Rolling" => Explain::new(tl!("Drag a cut to move it: one clip gets longer and the next shorter. The total length stays. Hold for more tools.")),
        "tools.RateStretch" => Explain::new(tl!("Drag a clip's end to change its speed, so the same footage fills the new length. Hold for more tools.")),
        "tools.Remix" => Explain::new(tl!("Drag the end of a music clip to rearrange the music so it fits the new length. Hold for more tools.")),
        "tools.Razor" => Explain::new(tl!(
            "Click a clip to cut it in two at the line. Shift-click anywhere in the tracks cuts all unlocked ones there, captions too, unless you changed that key."
        )),
        "tools.Slip" => Explain::new(tl!("Drag a clip to show an earlier or later part of its footage. Its place and length stay. Hold for more tools.")),
        "tools.Slide" => Explain::new(tl!("Drag a clip left or right. The clips next to it get shorter or longer to make room. Hold for more tools.")),
        "tools.Pen" => Explain::new(tl!(
            "Draws a shape in the Program monitor. In the Timeline, click a clip's line to add a keyframe (a point that sets a value), or drag a box to select some."
        )),
        "tools.Rectangle" => Explain::new(tl!("Drag on the picture in the Program monitor to draw a rectangle. Hold for more tools.")),
        "tools.Ellipse" => Explain::new(tl!("Drag on the picture in the Program monitor to draw an oval. Hold for more tools.")),
        "tools.Hand" => Explain::new(tl!(
            "Drag to move your view of the timeline or of a monitor's picture. Fit centers the picture again. The edit does not change. Hold for more tools."
        )),
        "tools.Zoom" => {
            Explain::new(tl!("Click in the Timeline to see it larger. Alt or Option-click shows more of it, unless you changed that key. Hold for more tools."))
        }
        "tools.Type" => Explain::new(tl!("Click on the picture in the Program monitor and type to add text. Hold for more tools.")),
        "tools.VerticalType" => Explain::new(tl!("Click on the picture and type to add text that runs from top to bottom. Hold for more tools.")),
        _ => return None,
    })
}

/// Whether `key` is a panel's menu button. The rows of the open menu are keyed under it (`panel.menu.<panel>.<row>`),
/// and a bin panel's id has a dot of its own (`bin.3`).
fn panel_menu(key: &str) -> bool {
    key.strip_prefix("panel.menu.").is_some_and(|panel| !panel.strip_prefix("bin.").unwrap_or(panel).contains('.'))
}

/// Panel frames, the Effects panel, the Media Browser, Metadata, Events and Progress.
fn browsing(key: &str) -> Option<Explain> {
    Some(match key {
        key if panel_menu(key) => Explain::new(tl!("Opens the menu of this panel, with its options.")),
        key if like("panel.drag.*", key) => Explain::new(tl!("Drag this to move this whole group of tabs to another place.")),
        "projectPanel.metadataDisplay" => Explain::new(tl!("Opens a window to choose which columns of details about your files are shown, and in what order.")),
        k if k == "edit.find" || like("*.searchAction.edit.find", k) => {
            Explain::new(tl!("Opens Find, to search for clips and markers by name or other details."))
        }
        key if like("effects.folder.*.toggle", key) || like("effects.presetFolder.*.toggle", key) => {
            Explain::new(tl!("Opens or closes this folder, to show or hide what is inside."))
        }
        "effects.presets.import" => Explain::new(tl!("Lets you choose preset files and adds them to your list. A preset is a saved set of effect settings.")),
        "effects.presets.scan" => Explain::new(tl!("Reads the presets folder again, so files you added or removed there show up here.")),
        "effects.deletePreset.ok" => Explain::new(tl!("Deletes this preset from your computer's preset list. This cannot be undone.")),
        "mediaBrowser.back" => Explain::new(tl!("Goes back to the folder you looked at before.")).needs(tl!("There is no earlier folder yet.")),
        "mediaBrowser.forward" => Explain::new(tl!("Goes forward again to the folder you came back from.")).needs(tl!("Use Go Back first.")),
        "mediaBrowser.up" => Explain::new(tl!("Goes to the folder that holds the one shown now.")).needs(tl!("You are already at the top.")),
        "mediaBrowser.fileTypes" => Explain::new(tl!("Chooses which kinds of files are listed here.")),
        "mediaBrowser.view.list" => Explain::new(tl!("Shows the files as a list with columns of details.")),
        "mediaBrowser.view.thumbnails" => Explain::new(tl!("Shows the files as small pictures.")),
        "mediaBrowser.thumbnailSize" => Explain::new(tl!("Drag to make the small pictures bigger or smaller.")),
        "mediaBrowser.ingest" => {
            Explain::new(tl!("When on, imported files are also copied or converted, as set in Ingest Settings. This is saved in the project."))
        }
        "mediaBrowser.ingestSettings" => Explain::new(tl!("Opens the settings for what Ingest does with files you import.")),
        "mediaBrowser.importAsImageSequence" => {
            Explain::new(tl!("When on, importing one numbered picture from this panel brings in the whole numbered series as one video clip."))
        }
        "mediaBrowser.menu.editColumns" => Explain::new(tl!("Opens a window to choose the columns of this list and their order.")),
        key if like("mediaBrowser.columns.up.*", key) => {
            Explain::new(tl!("Moves this column one place earlier in the list.")).needs(tl!("Only the name is before it, and the name always stays first."))
        }
        key if like("mediaBrowser.columns.down.*", key) => {
            Explain::new(tl!("Moves this column one place later in the list.")).needs(tl!("It is last already."))
        }
        key if key.strip_prefix("mediaBrowser.columns.").is_some_and(|name| ALL_COLUMNS.contains(&name)) => {
            Explain::new(tl!("Shows or hides this column in the Media Browser. Press OK to keep it.")).needs(tl!("The name is always shown."))
        }
        key if like("mediaBrowser.tree.*.toggle", key) => Explain::new(tl!("Shows or hides the folders inside this folder.")),
        "metadata.label" => Explain::new(tl!("Changes the color tag of this item. You can undo it.")),
        "events.clearAll" => Explain::new(tl!("Empties this list of messages. This cannot be undone. Your project and files do not change.")),
        "events.filter" => Explain::new(tl!("Chooses which messages are listed: all, warnings and errors, or errors only.")),
        "progress.showFinished" => Explain::new(tl!("Shows or hides the jobs that have already ended.")),
        key if like("progress.*.cancel", key) => Explain::new(tl!("Stops this job before it is finished.")),
        _ => return None,
    })
}

/// Find, Project Manager, New Workspace and Edit Workspaces.
fn dialogs(key: &str) -> Option<Explain> {
    Some(match key {
        "find.ok" => Explain::new(tl!("Goes to the first match and says how many there are. For the next one, use Edit, Find Next.")),
        "find.cancel" => Explain::new(tl!("Closes the Find window.")),
        "find.scope.project" => Explain::new(tl!("Searches the files and clips listed in the Project panel.")),
        "find.scope.timeline" => Explain::new(tl!("Searches the sequence open in the Timeline.")),
        "find.scope.markers" => Explain::new(tl!("Searches every marker (a note on a point in time) in the project.")),
        "find.in.all" => Explain::new(tl!("Searches both the names of clips and the markers, which are notes on points in time.")),
        "find.in.clips" => Explain::new(tl!("Searches only the names of clips.")),
        "find.in.markers" => Explain::new(tl!("Searches only the markers, which are notes on points in time.")),
        "find.markerIn.all" => Explain::new(tl!("Looks for your text in both the names and the comments of markers.")),
        "find.markerIn.name" => Explain::new(tl!("Looks for your text only in the names of markers.")),
        "find.markerIn.comment" => Explain::new(tl!("Looks for your text only in the comments of markers.")),
        "find.markerColor" => Explain::new(tl!("Finds only markers of the color you choose.")),
        "find.markerKind" => Explain::new(tl!("Finds only markers of the type you choose, such as comment or chapter.")),
        "find.match.all" => Explain::new(tl!("A result must fit every line of the search.")),
        "find.match.any" => Explain::new(tl!("A result needs to fit only one line of the search.")),
        "find.caseSensitive" => Explain::new(tl!("When on, capital and small letters must be the same as you typed them.")),
        key if like("find.row.*.column", key) => Explain::new(tl!("Chooses which detail of a file to search, such as its name.")),
        key if like("find.row.*.operator", key) => Explain::new(tl!("Chooses how your text must fit, such as contains or begins with.")),
        "pm.mode.collect" => Explain::new(tl!("Copies the files of the chosen sequences, with a new project, to another folder. This project stays as it is.")),
        "pm.mode.consolidate" => {
            Explain::new(tl!("Converts the used parts of your video and sound into new files, with a new project. This project stays as it is."))
        }
        key if like("pm.preset.*", key) => Explain::new(tl!("Uses this video format for the new converted files.")),
        key if like("pm.seq.*", key) => Explain::new(tl!("Includes this sequence and the files it uses in the new project.")),
        "pm.excludeUnused" => Explain::new(tl!("Leaves files and sequences that the chosen sequences do not use out of the new project.")),
        "pm.handles" => Explain::new(tl!("Sets how many extra frames are kept before and after each used part, so you can still make clips longer."))
            .needs(tl!("Choose Consolidate and Transcode first.")),
        "pm.includeProxies" => {
            Explain::new(tl!("Also copies the proxies, which are small copies of videos that play more smoothly.")).needs(tl!("Choose Collect Files first."))
        }
        "pm.includePreviews" => Explain::new(tl!("Also copies the preview files, which were rendered to play the timeline smoothly.")),
        "pm.calculate" => Explain::new(tl!("Works out how much disk space the new project needs. Nothing is copied yet.")),
        "pm.destination.browse" => Explain::new(tl!("Lets you choose the folder where the new project is written.")),
        "workspaces.save.ok" => Explain::new(tl!("Saves the current panel layout under this name. A saved workspace with the same name is replaced. No undo."))
            .needs(tl!("Type a name that no built-in workspace has.")),
        "workspaces.edit.rename" => {
            Explain::new(tl!("Changes the name of the selected workspace, which is a saved panel layout.")).needs(tl!("Select one of your own workspaces."))
        }
        "workspaces.edit.delete" | "workspaces.edit.restoreOriginal" => {
            Explain::new(tl!("Deletes your selected workspace, or puts a changed built-in one back to its original layout. No undo."))
                .needs(tl!("Select one you made or changed."))
        }
        _ => return None,
    })
}

/// Buttons of shared widgets, number fields and lists.
fn more_buttons(key: &str) -> Option<Explain> {
    Some(match key {
        k if k == "project.iconSize.track" || like("projectBin.*.iconSize.track", k) => {
            Explain::new(tl!("Drag to make the pictures in the Project panel bigger or smaller."))
        }
        "mediaBrowser.thumbnailSize.track" => Explain::new(tl!("Drag to make the pictures in the Media Browser bigger or smaller.")),
        _ => return None,
    })
}
