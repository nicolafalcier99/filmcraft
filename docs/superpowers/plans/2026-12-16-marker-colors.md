# Marker Colours Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Markers get their own eight bright colours with plain names (Red, Orange, Yellow, Green, Cyan, Blue, Purple, Pink), separate from the sixteen clip labels.

**Architecture:** The project file is unchanged: a marker still stores one of the sixteen `Label`s. Eight labels are the marker colours; the other eight show as the nearest of them. The project crate owns that mapping and the names; the engine's colour commands, Find and the Markers panel list the eight; craft-libs `craft-timeline` gets a `MarkerPalette` app value that markers paint and name from, which FilmCraft fills.

**Tech Stack:** Rust, egui, craft-libs (`../craft-libs`, path-patched).

**Spec:** Nick approved with "build" (2026-12-16) the proposal: "give markers their own set of 8 bright colours with plain colour names, separate from clip labels; saved projects don't change, each marker keeps its stored number but shows the new colour; a new marker is green and called Green."

## Global Constraints

- Do not change the project file format.
- Change the project through engine commands; everything works without a window.
- Colour is never the only signal: every swatch keeps its name.
- Never show a label twice on one screen (no two "Add Green Marker" commands).
- No new dependencies.

## Review Focus

- An old marker stored as a label outside the eight (Forest, Iris, …) shows as its nearest marker colour and its name.
- Find by colour "Green" finds markers stored as Green and as the labels that show as Green.
- A marker with a custom colour keeps that colour everywhere.
- The Light theme gets the deep set: bright yellow on a light ruler is unreadable.
- Renamed labels in Settings › Labels no longer rename markers.

---

### Task 1: The marker colour set (project crate)

**Files:** Modify `crates/project/src/label.rs`; tests in the same file.

**Produces:** `Label::MARKERS: [Label; 8]` = Rose (Red), Mango (Orange), Yellow, Green, Cerulean (Cyan), Blue, Violet (Purple), Magenta (Pink); `Label::as_marker(self) -> Label` (Iris→Cerulean, Caribbean→Green, Lavender→Violet, Forest→Green, Purple→Violet, Teal→Cerulean, Tan→Mango, Brown→Mango, the eight to themselves); `Label::marker_name(self) -> &'static str`; `Label::marker_rgb(self) -> [u8; 3]` (dark set) and `Label::marker_rgb_light(self) -> [u8; 3]`.

Dark: Red #fe6c66, Orange #fb8304, Yellow #f0d507, Green #3ddc5a, Cyan #00d4e6, Blue #589bfd, Purple #b385fb, Pink #fe5ec3. Light: #b63132, #9c5300, #776a0a, #097f23, #007785, #1c65c8, #8048b6, #ab3276.

- [ ] Test `every_label_shows_as_one_of_eight_marker_colours`: `as_marker` of all 16 is in `MARKERS`, of each of `MARKERS` itself; names are the eight plain names; Green's name is "Green".
- [ ] Run, see it fail; implement; run, see it pass.

### Task 2: Engine commands and Find

**Files:** `crates/engine/src/marker_color_commands.rs`, `crates/project/src/find/markers.rs`, their tests.

- [ ] Test: the registry has exactly eight `markers.add.*` commands, labelled "Add Red Marker" … "Add Pink Marker"; `markers.add.green` adds a Green marker; `shortcut_label` returns `None` (names no longer follow Settings › Labels).
- [ ] Test: Find `MarkerColor::Preset(Green)` matches a marker stored as Forest.
- [ ] Implement: eight `color_cmd!`s; `shortcut_label` gone or `None`; `matches` compares `as_marker()`.

### Task 3: `MarkerPalette` in craft-timeline (craft-libs)

**Files:** `crates/timeline/src/ui/mod.rs`, `ui/markers.rs`, `ui/markers/dialog.rs`; tests under `crates/timeline/tests`.

**Produces:** `pub struct MarkerPalette { pub colors: [Color32; 16], pub names: Option<Vec<Arc<str>>>, pub offered: Option<Vec<MarkerColor>> }` (EnvValue, default = the label palette's colours, no names, all sixteen offered) and `pub fn marker_palette(env) -> MarkerPalette`, `MarkerPalette::color(MarkerColor)`, `MarkerPalette::name<'a>(&'a self, words, MarkerColor) -> &'a str`.

- [ ] Test: with a `MarkerPalette` set, the marker lane paints a marker in its colour, not the label palette's; the marker dialog lists only the offered colours, by the palette's names.
- [ ] Implement: markers' `tint` and the dialog's swatches read `marker_palette`.

### Task 4: FilmCraft UI

**Files:** `crates/ui-egui/src/panels/labels.rs` (`marker_rgba(app, label, custom)`, `marker_palette(app)`), `panels/timeline.rs` (set `MarkerPalette` beside `LabelPalette`), `panels/monitor_time.rs` scope, `panels/marker_menu.rs`, `panels/markers_panel.rs`, `panels/menu_dialogs.rs` (Find list), `panels/timeline/model.rs`, `menu_model.rs:144` swatch; UI tests in `crates/ui-egui/tests/it/`.

- [ ] Test: the marker right-click colour menu lists the eight names; a Forest marker's Markers-panel stripe is the Green marker colour; Find's colour list is Any Color + eight + custom colours; renaming label Green in Settings › Labels does not rename the Green marker.
- [ ] Implement; full `filmcraft-ui-egui`, `filmcraft-engine`, `filmcraft-project`, `craft-timeline` tests and clippy; screenshot of ruler + menu, checked and deleted; commit; package and install.
