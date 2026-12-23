# Craft Link

Craft Link puts an EffectCraft composition in a FilmCraft timeline with no render in between: the two
applications stay linked. The composition is a bin item like any other: it plays, scrubs, trims and
exports. Its pictures and sound come live from EffectCraft, which FilmCraft starts in the background with
no window. When you save the project in EffectCraft, FilmCraft shows the new picture. It also works the
other way: EffectCraft can show a FilmCraft sequence as footage, and then FilmCraft is the program in the
background.

Every action is an engine command (`link.*`), so the CLI, the control channel and MCP agents can do what
the menus do.

A list of the files that make up the feature is at the end: [What is in the tree](#what-is-in-the-tree).

## What you do

### Import a composition

1. Save the composition's project in EffectCraft (FilmCraft reads the saved file, never unsaved changes).
2. In FilmCraft choose **File ▸ Craft Link ▸ Import EffectCraft Composition…** and pick the `.ecproj`.
   Picking an `.ecproj` in **File ▸ Import…**, or dropping one on the bin, the timeline or the window, opens
   the same list. One EffectCraft project is taken at a time; when several are dropped together the status
   line says how many were left out. Media files picked or dropped with it import as usual.
3. FilmCraft starts EffectCraft in the background and lists the project's compositions. This can take
   some seconds. Tick the ones you want and press **Import**.

Each composition becomes one bin item with the composition's size, frame rate, length and (when it has
sound) a stereo audio stream. Media properties show the container as `Craft Link` and the codec as
`EffectCraft composition`. The whole import is one undo step. A composition the project already links
gets no second item. New items get the label from Settings ▸ Labels ▸ Label Defaults ▸ Craft Link.

For every composition FilmCraft writes a small link file (see [Link files](#link-files)). If the import
of a link file fails, the file this import wrote is removed again.

### See a change

Save in EffectCraft. Nothing else is needed: no export, no re-import.

- While FilmCraft asks the item for pictures (playing, scrubbing, drawing thumbnails), it looks at the
  EffectCraft project file at most every quarter of a second. After a save it throws away the pictures it
  kept and asks EffectCraft for new ones.
- While the project holds a linked item, the window also looks at the link files every two seconds and
  when it comes back to the front, with Settings ▸ Media ▸ Automatically refresh growing files on or off.
  A save of the EffectCraft project is a change of the linked item: it takes the composition's new size,
  rate and length, and its rendered previews are stale. A renamed composition renames the item and its
  clips, unless you named them. A start timecode set with Modify Timecode stays until its Reset. The
  changed link is opened on a background thread, so a busy EffectCraft does not hold up the window.
- `media.refreshChanged` does that look on the spot, and waits for it.
- **File ▸ Craft Link ▸ Refresh Linked Compositions** (`link.refresh`) opens every linked item again now.
  It is not an undo step.
- FilmCraft keeps no waveform and no transcript of a linked item in the media cache on disk: they would be
  of the composition as it was before a save.

### Edit Original

Select a linked clip or bin item and choose **File ▸ Craft Link ▸ Edit Original** (`link.editOriginal`).
EffectCraft opens with the project the composition is in. Three clips from one project open it once.
Nothing in the FilmCraft project changes.

- It opens the project, not the one composition inside it.
- Only a project is handed to EffectCraft: the link file must name an `.ecproj` (or `.ecprojx`) file that is
  there. A link file that names anything else (a program, a script) is refused, and nothing is started.
- On macOS it starts a new EffectCraft with the project (`open -n -a`), also when EffectCraft is already
  running.
- **Edit Original** is also in the context menu of a clip in the timeline and of an item in the bin.
- Edit ▸ Edit Original (⌘E, `edit.editOriginal`), the command for media files, does the same for a linked
  item: when the selection (or its `items`) holds one, it hands the first linked item to
  `link.editOriginal` and opens nothing else of the selection. Without a linked item it works as before.

### Replace With EffectCraft Composition

Select video clips in the timeline and choose **Clip ▸ Replace With EffectCraft Composition**, also in the
clip's context menu (`link.replaceWithComposition`). FilmCraft has EffectCraft write a new project with one composition:

- the sequence's frame size and frame rate, as long as the selection;
- one layer per clip, at the same time and in the same stacking order, pointing at the clip's whole media
  file (by its full path);
- audio clips linked to the selected video clips go too, selected or not. Sound that sits exactly under
  its picture is the sound of that layer; linked sound that was slipped or trimmed apart is a layer of its
  own.

The clips are then replaced by one clip of the linked composition over the same span, on the lowest
selected video track. The new composition is named `<sequence> Linked Comp 01` (then `02`, …).

What it does not carry: effects, motion, opacity, volume and transitions of the clips stay behind.

Refused, each with its own message and before anything is written: a project that was never saved; clips
on a locked track; clips that are not plain media files played forward at normal speed (nested sequences,
subclips, graphics, generated clips, offline or missing media, clips that are linked compositions already,
speed changes, frame holds, multi-camera clips).

The import and the timeline change are one undo step. The new `.ecproj` and its link file stay on disk
after Undo, and also when the timeline change fails: the error then says where the composition is.

### A FilmCraft sequence in EffectCraft

In EffectCraft, choose File ▸ Craft Link ▸ Import FilmCraft Sequence… (see EffectCraft's own
`docs/craft-link.md`), or hand a sequence over from FilmCraft. Save the FilmCraft project first:
EffectCraft reads the saved file. Then, with sequences selected in the Project panel or a bin:

- **Edit ▸ Copy as Craft Link** (`link.copySequence`), or ⌘C there, writes one `.craftlink` file per
  sequence into the `Craft Link` folder beside the project and puts the files on the system clipboard, to
  paste in EffectCraft or Finder.
- **Drag the sequences out of the window** onto EffectCraft or Finder (macOS only for now; elsewhere the
  status line says to use Copy as Craft Link).

EffectCraft starts FilmCraft in the background (`FilmCraft --link-serve`, or `filmcraft-cli link-serve`),
and that helper answers with:

- **the list of sequences** of the project, by item id and name. Merged clips are not listed; multi-camera
  source sequences are.
- **pictures**: the program picture as Export Frame renders it: every effect on, visible caption tracks
  drawn, read from the full-resolution media, never from proxies. Where no clip covers the frame the picture
  is transparent.
- **sound**: the sequence's Mix as stereo (a 5.1 Mix is folded down), at most 10 seconds per answer.

The helper only reads. It takes no project lock, starts no auto-save and no recovery journal, reads and
writes no settings, checks for no update and opens no window, so you can have the same project open in
FilmCraft. It reads the project file again when FilmCraft saves it; a file that is being written at that
moment is tried again for up to two seconds, then the last good read is used. It keeps at most 4 projects
loaded.

### Paste and drop

Files copied in Finder or EffectCraft paste into FilmCraft, and files dropped on it work the same way: a
`.craftlink` imports as media, and an `.ecproj` opens the list of its compositions. Pasted with the
Timeline focused, or dropped on it, what is chosen is placed there too. A paste leaves out the link files
of FilmCraft's own sequences, since FilmCraft cannot link to itself.

## Link files

A linked item is a small JSON file, `<name>.craftlink`:

```json
{"craftLink":1,"app":"effectcraft","project":"../Graphics/intro.ecproj","target":"12","name":"Intro"}
```

| Key | Meaning |
|---|---|
| `craftLink` | Always `1`. |
| `app` | The application the project belongs to: `effectcraft` or `filmcraft`. |
| `project` | The project file. Relative to the link file's own folder when that is possible, else a full path. |
| `target` | The composition's id in the project (stable across saves and renames). |
| `name` | The composition's name when the link was made. |

When the id is no longer in the project, the composition with that name is used.

**Where they are kept.** In a folder called `Craft Link` beside the FilmCraft project file:

```
My Film/
  My Film.fcproj
  Craft Link/
    intro - Title.craftlink              an imported composition: "<ecproj name> - <composition name>"
    intro - Title 2.craftlink            the same name was taken by another link
    Edit Linked Comp 01.ecproj           made by Replace With EffectCraft Composition
    Edit Linked Comp 01.craftlink
```

- A link file that is there already is used again when it names the same composition. It is never
  written over when it names another one: the next numbered name is taken.
- A project that has never been saved has no folder of its own, so an import writes `Craft Link` beside
  the EffectCraft project instead. Replace With EffectCraft Composition asks you to save first.
- The `.fcproj` format is unchanged. The bin item is an ordinary media item whose file is the `.craftlink`.
  A FilmCraft without Craft Link opens such a project, shows these items as media it cannot read, and
  saves the project unchanged.
- A proxy made for a linked item plays only until a save of the EffectCraft project is seen: it is then
  stale, and the link itself plays.
- **File ▸ Project Manager** (collect) writes each link file anew for its new folder, so the copy leads to
  the same EffectCraft project. That project is not collected, and the job says so. Consolidate and
  Transcode renders the used part of a linked item into a movie.

## How EffectCraft is found

FilmCraft takes the first of these that is a file:

1. the environment variable `CRAFT_LINK_EFFECTCRAFT`: the path of a program;
2. the setting **Settings ▸ Craft Link ▸ EffectCraft application** (`craftLink.effectcraftPath`);
3. on macOS the applications `EffectCraft Patched.app`, then `EffectCraft.app`, each in `~/Applications`
   and then in `/Applications`;
4. next to the running FilmCraft program: `EffectCraft`, `effectcraft`, `effectcraft-cli`;
5. `effectcraft-cli` in a folder of `PATH`.

A program whose name starts with `effectcraft-cli` is started as `effectcraft-cli link-serve`, any other as
`EffectCraft --link-serve`. EffectCraft looks for FilmCraft the same way (`CRAFT_LINK_FILMCRAFT`,
`FilmCraft Patched.app`, `filmcraft-cli`).

**The setting.** Empty means "find it automatically". Otherwise it is the full path of the application
(`/Applications/EffectCraft Patched.app`; FilmCraft takes the program inside it) or of the program itself.
A value is refused unless it is a full path to a file that is there and whose name starts with
`EffectCraft` or `effectcraft-cli`. If the file goes away later, FilmCraft looks in the other places. A
helper that is already running keeps running when the setting changes; the new choice counts from the
next start of the helper.

One helper is started at the first request and kept for all linked items; requests go to it one at a
time. `link.status` says which program was found and whether it answered.

## When something is missing

| What is missing | What you see |
|---|---|
| EffectCraft is not installed | Import, Replace With and Edit Original stop with a sentence that says what to do (install EffectCraft Patched in the Applications folder, or set `CRAFT_LINK_EFFECTCRAFT`); nothing is changed and no link file is left behind. A linked item already in the project shows the media-offline slate. `link.status` answers `found: false` with the sentence in `error`. |
| The EffectCraft found has no Craft Link (an official build) | It does not answer the first question; the commands fail with "this EffectCraft has no Craft Link (needs EffectCraft Patched)" and a linked item is offline. `link.status` answers `found: true`, `ready: false` and the sentence in `error`. |
| The `.ecproj` was moved, renamed or deleted | The item does not open and shows the slate, with EffectCraft's reason. Edit Original says where it looked: put the project back, or import the composition again. |
| The composition was deleted from the project | The item does not open and shows the slate; the message names the composition. (A composition that was only renamed is still found by its id.) |
| EffectCraft's helper stops while FilmCraft runs | It is started again at the next request. After three starts in a row that fail, FilmCraft waits five seconds before it tries again and answers the same error meanwhile. |
| The `.craftlink` file is missing | The item is offline like any media file that is gone. File ▸ Link Media… can point it at the file's new place. |
| The setting names a file that is gone | FilmCraft looks in the usual places instead. |

An item that is offline keeps its size, rate and length, so the timeline keeps its shape. After you fix
the cause, **Refresh Linked Compositions** opens the items again.

## Limits

- **Changes show at a save.** Unsaved work in EffectCraft is never shown.
- **Speed.** Nothing has been measured yet. By design: one helper answers one request at a time; it
  renders each frame when asked, and the frame crosses to FilmCraft uncompressed. A heavy composition will
  not play in real time. What helps: FilmCraft asks only for the size the view needs (full, half, a
  quarter or an eighth: a small monitor or a thumbnail gets a small render) and keeps rendered frames
  (about 512 MB for all linked items together) until the EffectCraft project is saved again, so a second
  pass over the same range is fast.
- **A project moved without its `Craft Link` folder** loses its linked items: they are offline until the
  folder is beside the project again (or you relink them with File ▸ Link Media…). Move the folder with
  the project. The link file names the EffectCraft project relative to its own folder when it can, so keep
  the `.ecproj` at the same place relative to the `Craft Link` folder, or import the composition again. A
  composition made by Replace With points at its footage by full path: moving that footage is fixed in
  EffectCraft.
- **Waiting has an end.** FilmCraft waits at most 20 seconds for the helper to start and answer, 2 minutes
  for a project to be read or written, 2 minutes for one picture and 1 minute for a piece of sound. Past
  that the request fails, the helper is stopped, and the next request starts it again.
- **A link inside a link.** A composition may hold a FilmCraft sequence that holds a linked composition:
  each level starts one more helper. Past four levels no helper is started and the item fails with "links
  are nested too deep (does a link contain itself?)", so a link that contains itself cannot run forever.
- **Picture format.** 8 bits a channel, sRGB, square pixels. A composition's transparency is kept.
- **Sound** of a linked item is stereo.
- **Not linked:** a composition larger than 16384 pixels on a side, faster than 1000 frames a second,
  longer than 24 hours, or with no frames.
- **Export.** An export reads the linked item like any media. When a frame or a piece of sound of it
  cannot be read on the way (EffectCraft's helper fails), the export stops and fails, naming the item. An
  item that is offline from the start is exported as the media-offline slate and reported as offline.
  The same failure stops render previews (the segment stays unrendered), AAF and OMF audio renders and
  video mixdowns, proxies and transcodes, Normalize Mix Track (the fader stays) and the frames and sound
  FilmCraft serves to EffectCraft: none of them is kept with the composition missing. Nothing stops a save in EffectCraft from landing in the middle of an export; don't save there while
  FilmCraft exports.
- **Monitors.** A linked item that cannot be read shows the unreadable slate at once. After it reads
  again, its thumbnails, Source monitor pictures and sequence pictures are made anew.
- **Desktop only.** The web build cannot start another program; there the commands are disabled and say so.

## Commands

`filmcraft-cli commands <name>` prints the exact parameters of a command.

| Command | Menu | Params | Answer |
|---|---|---|---|
| `link.importComposition` | File ▸ Craft Link ▸ Import EffectCraft Composition… | `project` (full path of an `.ecproj`), `targets` (list of composition ids, or names where no id matches) or `target` (one of them); all compositions when both are absent; `bin` (bin id; the root when absent) | `items` (new item ids), `existing` (items that already link a chosen composition), `files` (link files of the new items), `folder`, `project`, `stamp`, `errors` |
| `link.listTargets` | (query) | `project` | `targets`: each with `id`, `name`, `width`, `height`, `frameRate` (`num`, `den`), `frames`, `hasAlpha`, `audio` (`sampleRate`, `channels`) when it has sound; `stamp` (`size`, `mtimeNs`) of the project file; `app`, `project` |
| `link.copySequence` | Edit ▸ Copy as Craft Link | `items` (sequence item ids; the sequences selected in the Project panel when absent) | `files`, `sequences`, `written`, `folder`, `project`, `unsaved`, `errors`. The clipboard is not touched. |
| `link.refresh` | File ▸ Craft Link ▸ Refresh Linked Compositions | none | `refreshed` (item ids), `errors`. Fails when no item could be opened. |
| `link.status` | (query) | `hello` (default `true`; `false` only looks for EffectCraft and starts nothing) | `app`, `name`, `found`, `ready`, `expectedProtocol` always; `program`, `args` when found; `protocol`, `version` when it answered; `error` when not |
| `link.editOriginal` | File ▸ Craft Link ▸ Edit Original | `clip` (a timeline clip id) or `item` (a bin item id); the selection when neither is given; `dryRun` (answer what would open, start nothing) | `opened`: each with `item`, `linkFile`, `app`, `appName`, `project`, `target`, `name`, `with` (the application started); `launched` |
| `link.replaceWithComposition` | Clip ▸ Replace With EffectCraft Composition | `clips` (clip ids; the selected clips when absent) | `project` (the new `.ecproj`), `link` (its link file), `composition` (`id`, `name`), `item`, `clips` (the new clips), `replaced`, `layers`, `frames` |

Other commands that take part:

- `file.import` with an `.ecproj` among its `paths` runs `link.importComposition` for it with every
  composition (no list to tick). A reason for a project that could not be linked is in the answer's errors.
- `file.import` with a `.craftlink` among its `paths` imports that link file as it is.
- `media.refreshChanged` reads linked items again when their EffectCraft project was saved.
- `media.relink` works for a moved `.craftlink` as for any file.
- `prefs.set {"key": "craftLink.effectcraftPath", "value": "/Applications/EffectCraft Patched.app"}` sets
  the setting; an empty text clears it. The value is checked as the Settings window checks it. The
  setting names a program FilmCraft starts, so a later build may leave it to the person alone, as the AI
  Integrations settings are (**planned**, not decided).

For example:

```
link.status          {}
link.listTargets     {"project": "/Films/Graphics/intro.ecproj"}
link.importComposition {"project": "/Films/Graphics/intro.ecproj", "targets": ["12"]}
link.editOriginal    {"item": 57, "dryRun": true}
link.refresh         {}
```

`link.listTargets`, `link.importComposition`, `link.replaceWithComposition` and `link.status` (without
`hello: false`) start EffectCraft's helper and wait for its answer.

## What is in the tree

| Part | Where |
|---|---|
| `link.importComposition`, `link.listTargets`, `link.refresh`, `link.status` | `crates/engine/src/craft_link.rs` |
| `link.editOriginal` | `crates/engine/src/craft_link_open.rs` |
| `link.replaceWithComposition` | `crates/engine/src/craft_link_replace.rs` |
| `link.copySequence` | `crates/engine/src/craft_link_copy.rs` |
| The setting and the label default | `crates/engine/src/craft_link_settings.rs`, `settings/schema.rs` |
| The import dialog | `crates/ui-egui/src/panels/craft_link.rs` |
| Copy, paste and drag out | `crates/ui-egui/src/craft_link_copy.rs`, `craft_link_clipboard.rs`, `craft_link_drag.rs`; `apps/filmcraft/src/drag_out.rs` |
| `.ecproj` in File ▸ Import and drops | `crates/ui-egui/src/app/files.rs`, `app/input.rs`, `panels/timeline/drops.rs`, `crates/engine/src/commands.rs` |
| A link file as a media source | `crates/link/src/source.rs`; every media pool starts with its opener (`MediaPool::default`) |
| A save seen by the media watch | `crates/link/src/watch.rs`, `crates/engine/src/media_watch.rs` |
| The helper (`--link-serve`, `link-serve`) | `crates/link-host`, `apps/filmcraft/src/link_serve.rs`, `apps/filmcraft-cli/src/link_serve.rs` |
| The protocol, link files, the search, the helper process | `crates/craft-link` (the same source as EffectCraft's) |

The protocol itself (messages, framing, timeouts) is described in EffectCraft's `docs/craft-link.md`; both
applications build the same `crates/craft-link`.
