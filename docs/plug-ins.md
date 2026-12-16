# How to write a plug-in

A plug-in adds a few controls and a button to the **Plug-ins** panel (Window ▸ Plug-ins). The button runs
FilmCraft commands on the clips you selected, with the values of the controls. One press is one undo step.

A plug-in is data only: one text file. It cannot hold a script or a program, and it cannot reach the internet
or your files. It can only use things FilmCraft can already do.

## Where it goes

Each plug-in is one folder with one file called `plugin.json`:

```
Plug-ins/
  Fade In and Out/
    plugin.json
  My Plug-in/
    plugin.json
```

The `Plug-ins` folder is inside FilmCraft's data folder. **Open Folder** in the panel shows it. After you add
or change a file, press **Reload** in the panel. A plug-in with a mistake stays in the list with the reason
next to it; the others keep working.

## The smallest plug-in

```json
{
  "schema": 1,
  "id": "me.violet-label",
  "name": "Violet Label",
  "description": "Gives the selected clips the Violet label.",
  "controls": [
    { "type": "button", "id": "go", "label": "Label Clips", "action": "label" }
  ],
  "actions": [
    {
      "id": "label",
      "steps": [
        { "command": "edit.label", "target": "selectedClips", "params": { "label": "Violet" } }
      ]
    }
  ]
}
```

| Key | Meaning |
|---|---|
| `schema` | Always `1`. |
| `id` | Your own short id: letters, digits, dots, dashes, underscores. Two plug-ins cannot share one, and one id cannot be another followed by a dot (`me.fade` beside `me.fade.slow`): the second folder read is refused. The panel uses `search`, `reload`, `openFolder` and `broken` for its own parts: an id cannot be one of them, or start with `broken.`. |
| `name` | Shown in the panel and as the name of the undo step. Up to 80 characters. |
| `description`, `version`, `author` | Optional texts. |
| `controls` | What the panel draws. Up to 32. |
| `actions` | What the buttons run. Up to 16, each with up to 32 steps. |

## Controls

Every control has a `type`, an `id` and a `label`. A control id is letters, digits, dashes and underscores (no dots). `enabled` and `reset` cannot be control ids: the panel uses them for the switch and the Reset button of every plug-in.

| `type` | Extra keys | Value given to commands |
|---|---|---|
| `slider` | `min`, `max` (both needed), `step`, `default` | a number |
| `number` | `min`, `max`, `step`, `default` | a number |
| `checkbox` | `default` (`true` or `false`) | `true` or `false` |
| `dropdown` | `options` (a list of texts), `default` | the chosen text |
| `text` | `default` | the text |
| `color` | `default` (like `"#ff8800"`) | a text like `"#ff8800"` |
| `button` | `action` (the id of an action) | none |

The panel remembers the last values of each plug-in. **Reset** puts the defaults back.

## Steps

A step runs one command.

```json
{
  "command": "sequence.applyVideoTransition",
  "target": "selectedVideoClips",
  "only": "freeStart",
  "when": ["fadeIn"],
  "params": { "effect": "cross_dissolve", "edge": "in", "frames": "{frames}" }
}
```

- `command`: one of the allowed commands below.
- `params`: the command's parameters. Write `"{id}"` to put in the value of the control with that id. When
  the whole text is `"{id}"` the value keeps its type (a number stays a number). Inside a longer text, as in
  `"Take {n}"`, it is written as text.
- `target` (optional): run the command on the selected clips: `selectedClips`, `selectedVideoClips` or
  `selectedAudioClips`. Do not write `clip` or `clips` in `params` yourself.
- `only` (optional, with `target`): keep only the clips whose edge is as you say. `freeStart` and `freeEnd`:
  no other clip touches that edge on its track. `touchingStart` and `touchingEnd`: another clip does.
- `when` (optional): a list of check box ids. The step runs only when all of them are on.

If a step fails, everything that press did is put back, and the panel says which step failed and why.

## Allowed commands

| Command | What it does | Main parameters |
|---|---|---|
| `sequence.applyVideoTransition` | A fade or dissolve on a picture clip | `effect`, `edge` (`in` or `out`), `frames` |
| `sequence.applyAudioTransition` | A fade or crossfade on a sound clip | `effect`, `edge`, `frames` |
| `effects.apply` | Adds an effect to the clips | `effect` |
| `effects.setParam` | Changes one setting of an effect | `effect`, `param`, `value` |
| `effects.remove` | Removes an effect | `index` |
| `edit.label` | Sets the label colour | `label` (a label name or `#RRGGBB`) |
| `clip.rename` | Renames the clips | `name` |
| `clip.enable` | Turns the clips on or off | |
| `clip.link` | Links or unlinks the clips | |
| `clip.scaleToFrameSize` | Scale to Frame Size on the selected clips (no `target`) | |
| `clip.speedDuration` | Changes the speed | `speed` (percent), `reverse`, `ripple` |
| `clip.audioGain` | Changes the audio gain | `mode`, `db` |
| `clip.frameHold` | Adds a frame hold | |
| `markers.add` | Adds a marker at the playhead (no `target`) | `name`, `comment`, `color` |

`filmcraft-cli commands <name>` lists the exact parameters of a command. Every other command is refused:
nothing that opens, saves, deletes or exports files, changes settings, quits the app or runs another plug-in.

## What is refused

- A `plugin.json` larger than 64 KB, or with more controls, actions or steps than the limits above.
- A command that is not in the list.
- A parameter that is a file path or an address: a parameter called `path`, `file`, `folder`, `url` and the
  like, and a text that starts like a path (`/`, `~/`, `./`, `../`, `C:\`) or holds `://`. Outside a clip's name
  and a marker's name and comment, a text with `/` or `\` in it, `.`, `..`, a drive (`C:a.mov`) and a home folder
  (`~someone`) are refused too; words such as `Q: What now?` or `~5 minutes` are not. This also holds for what
  you type into a text control.
- Hidden or control characters in names and labels.
- A plug-in folder or a `plugin.json` that is a link to somewhere else.

## Without the window

The panel only sends commands, so a script (`filmcraft-cli run`) and the control channel can do the same:

```
plugins.list
plugins.run        {"plugin": "filmcraft.fade-in-out", "values": {"frames": 8}}
plugins.setValues  {"plugin": "filmcraft.fade-in-out", "values": {"frames": 8}}
plugins.reset      {"plugin": "filmcraft.fade-in-out"}
plugins.setEnabled {"plugin": "filmcraft.fade-in-out", "enabled": false}
plugins.reload
```

`values` in `plugins.run` are used for that run only. `plugins.setValues` remembers them.

`plugins.list` answers the plug-ins, the broken ones with their reason, and `folderError`: why the Plug-ins folder
itself cannot be used (it is a link to somewhere else, it is not a folder, it cannot be read). It is `null` when the
folder is fine or is not there yet.
