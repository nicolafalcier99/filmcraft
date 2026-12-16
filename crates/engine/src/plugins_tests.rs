//! Tests of [`crate::plugins`]: data-only plug-ins are read from the data folder without trusting
//! them, run only allowed commands, and one press is one undo step that is taken back whole when a
//! step fails. The Fade In and Out example is driven on the demo project.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use filmcraft_project::{ClipId, TrackKind, Transition};
use filmcraft_time::Tick;
use serde_json::{Value, json};

use crate::Session;
use crate::media_test_util::tmp_dir;
use crate::plugins::{EXAMPLE_FOLDER, EXAMPLE_MANIFEST, FOLDER, GUIDE, GUIDE_FILE, MANIFEST_FILE, Plugins, STATE_FILE, manifest};

const FADE: &str = "filmcraft.fade-in-out";

/// A data folder whose `Plug-ins` folder holds `plugins` (folder name, manifest text).
fn data_dir(plugins: &[(&str, &str)]) -> PathBuf {
    // `tmp_dir` names a folder by the clock: two tests that start in the same microsecond would share one, and each
    // would list the other's plug-ins. The count keeps them apart.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = tmp_dir(&format!("plugins-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    for (folder, text) in plugins {
        let d = dir.join(FOLDER).join(folder);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(MANIFEST_FILE), text).unwrap();
    }
    dir
}

/// The demo project, with the plug-ins of `dir` loaded.
fn demo(dir: &Path) -> Session {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.plugins.set_dir(dir);
    s
}

/// The demo project without any transition, with the Fade In and Out example loaded.
fn fade_demo() -> Session {
    let mut s = demo(&data_dir(&[(EXAMPLE_FOLDER, EXAMPLE_MANIFEST)]));
    s.edit("Clear Transitions", |p, st| {
        let q = p.sequence_mut(st.active_sequence.unwrap()).unwrap();
        for t in q.all_tracks_mut() {
            t.transitions.clear();
        }
        Ok(())
    })
    .unwrap();
    s
}

fn listed(s: &mut Session) -> Vec<Value> {
    s.execute("plugins.list", json!({})).unwrap()["plugins"].as_array().unwrap().clone()
}

fn plugin<'a>(list: &'a [Value], folder: &str) -> &'a Value {
    list.iter().find(|p| p["folder"] == folder).unwrap_or_else(|| panic!("no plug-in in folder {folder}: {list:?}"))
}

/// The clips of track `index` of `kind`, in timeline order.
fn clips(s: &Session, kind: TrackKind, index: usize) -> Vec<ClipId> {
    s.active_sequence().unwrap().tracks(kind)[index].items.iter().map(|i| i.id).collect()
}

fn transitions(s: &Session, kind: TrackKind, index: usize) -> Vec<Transition> {
    s.active_sequence().unwrap().tracks(kind)[index].transitions.clone()
}

fn fade(s: &mut Session, values: Value) -> crate::Result<Value> {
    s.execute("plugins.run", json!({"plugin": FADE, "values": values}))
}

/// A one-button manifest whose button runs `steps`.
fn one_action(id: &str, controls: &str, steps: &str) -> String {
    let comma = if controls.is_empty() { "" } else { "," };
    format!(
        r#"{{"schema":1,"id":"{id}","name":"Test {id}","controls":[{controls}{comma}{{"type":"button","id":"go","label":"Go","action":"go"}}],
            "actions":[{{"id":"go","steps":[{steps}]}}]}}"#
    )
}

#[test]
fn a_broken_manifest_shows_its_reason_and_the_others_still_load() {
    let good = one_action("good", "", r#"{"command":"edit.label","target":"selectedClips","params":{"label":"Violet"}}"#);
    let no_name = r#"{"schema":1,"id":"x","controls":[],"actions":[]}"#;
    let dir = data_dir(&[("a-good", &good), ("b-not-json", "{ this is not json"), ("c-no-name", no_name), ("d-newer", r#"{"schema":2,"id":"n","name":"N"}"#)]);
    std::fs::create_dir_all(dir.join(FOLDER).join("e-empty")).unwrap();
    let mut s = demo(&dir);
    let list = listed(&mut s);
    assert_eq!(list.len(), 5, "every folder is listed: {list:?}");
    assert!(plugin(&list, "a-good")["error"].is_null(), "{list:?}");
    for broken in ["b-not-json", "c-no-name", "d-newer", "e-empty"] {
        let why = plugin(&list, broken)["error"].as_str().unwrap_or_default();
        assert!(!why.is_empty(), "{broken} says why it cannot load");
    }
    assert!(plugin(&list, "e-empty")["error"].as_str().unwrap().contains(MANIFEST_FILE));
    // the good one still runs
    s.state.selection = vec![clips(&s, TrackKind::Video, 0)[0]];
    s.execute("plugins.run", json!({"plugin": "good"})).unwrap();
    // and a broken one answers with its reason instead of running
    let e = s.execute("plugins.run", json!({"plugin": "x"})).unwrap_err().to_string();
    assert!(!e.is_empty());
}

#[test]
fn hostile_manifests_are_refused_without_a_panic() {
    let deep = format!("{}1{}", "[".repeat(5000), "]".repeat(5000));
    let huge_text = format!(r#"{{"schema":1,"id":"h","name":"{}"}}"#, "n".repeat(100_000));
    let many_controls: Vec<String> = (0..manifest::MAX_CONTROLS + 1).map(|n| format!(r#"{{"type":"checkbox","id":"c{n}","label":"C"}}"#)).collect();
    let too_many = format!(r#"{{"schema":1,"id":"m","name":"M","controls":[{}]}}"#, many_controls.join(","));
    let cases = [
        deep.as_str(),
        huge_text.as_str(),
        too_many.as_str(),
        "",
        "null",
        "[]",
        "\u{0}\u{0}\u{0}",
        r#"{"schema":1e999,"id":"a","name":"A"}"#,
        r#"{"schema":1,"id":"../../etc","name":"A"}"#,
        r#"{"schema":1,"id":"a","name":"A\u202Eevil"}"#,
        r#"{"schema":1,"id":"a","name":"A","controls":[{"type":"slider","id":"s","label":"S","min":0,"max":1e999}]}"#,
        r#"{"schema":1,"id":"a","name":"A","controls":[{"type":"slider","id":"s","label":"S","min":5,"max":1}]}"#,
        r#"{"schema":1,"id":"a","name":"A","controls":[{"type":"script","id":"s","label":"S","run":"rm -rf"}]}"#,
        r#"{"schema":1,"id":"a","name":"A","controls":[{"type":"button","id":"b","label":"B","action":"missing"}]}"#,
        r#"{"schema":1,"id":"a","name":"A","actions":[{"id":"x","steps":[{"command":"edit.label","params":{"label":"{nobody}"}}]}]}"#,
        r#"{"schema":1,"id":"a","name":"A","actions":[{"id":"x","steps":[{"command":"edit.label","only":"freeStart"}]}]}"#,
        r#"{"schema":1,"id":"a","name":"A","actions":[{"id":"x","steps":[{"command":"markers.add","target":"selectedClips"}]}]}"#,
    ];
    for text in cases {
        let shown: String = text.chars().take(80).collect();
        assert!(manifest::Manifest::parse(text.as_bytes()).is_err(), "accepted: {shown}");
    }
    let oversized = format!(r#"{{"schema":1,"id":"big","name":"Big","description":"{}"}}"#, " ".repeat(manifest::MAX_MANIFEST_BYTES as usize));
    let dir = data_dir(&[("big", &oversized)]);
    let mut s = demo(&dir);
    assert!(!plugin(&listed(&mut s), "big")["error"].is_null(), "a manifest over the size limit is not read");
}

#[test]
fn a_command_outside_the_allowed_list_is_refused() {
    for command in [
        "file.save",
        "file.exportMedia",
        "file.open",
        "file.import",
        "prefs.set",
        "plugins.run",
        "export.quick",
        "project.removeUnused",
        "command.list",
        "no.such.command",
    ] {
        let text = one_action("bad", "", &format!(r#"{{"command":"{command}"}}"#));
        let why = manifest::Manifest::parse(text.as_bytes()).unwrap_err();
        assert!(why.contains(command), "{command}: the reason names the command: {why}");
    }
    // every allowed command exists, and none of them is of a family that touches files, settings or the app
    for id in manifest::ALLOWED_COMMANDS {
        assert!(crate::commands::find(id).is_some(), "{id} is a FilmCraft command");
        for family in
            ["file.", "export.", "prefs.", "plugins.", "window.", "jobs.", "media.", "mediaBrowser.", "project.", "tts.", "presets.", "shortcuts.", "app."]
        {
            assert!(!id.starts_with(family), "{id} is of the refused family {family}");
        }
    }
}

#[test]
fn a_parameter_that_is_a_file_path_is_refused() {
    for path in ["/etc/passwd", "~/Movies/a.mov", "../outside", "C:\\Users\\a", "file:///tmp/a"] {
        let text = one_action("p", "", &format!(r#"{{"command":"clip.rename","target":"selectedClips","params":{{"name":{}}}}}"#, json!(path)));
        assert!(manifest::Manifest::parse(text.as_bytes()).is_err(), "{path} was accepted in a manifest");
    }
    let keyed = one_action("p", "", r#"{"command":"clip.rename","target":"selectedClips","params":{"path":"a"}}"#);
    assert!(manifest::Manifest::parse(keyed.as_bytes()).is_err(), "a `path` parameter was accepted");
    // a path typed into a text control is refused when the button is pressed, and nothing changes
    let typed =
        one_action("typed", r#"{"type":"text","id":"t","label":"Name"}"#, r#"{"command":"clip.rename","target":"selectedClips","params":{"name":"{t}"}}"#);
    let mut s = demo(&data_dir(&[("typed", &typed)]));
    s.state.selection = vec![clips(&s, TrackKind::Video, 0)[0]];
    let before = Arc::clone(&s.project);
    let e = s.execute("plugins.run", json!({"plugin": "typed", "values": {"t": "/Users/someone/secret.mov"}})).unwrap_err().to_string();
    assert!(e.contains("path"), "{e}");
    assert!(Arc::ptr_eq(&before, &s.project));
    // an ordinary name goes through
    s.execute("plugins.run", json!({"plugin": "typed", "values": {"t": "Opening shot"}})).unwrap();
    assert!(!Arc::ptr_eq(&before, &s.project));
}

#[test]
fn one_press_is_one_undo_step() {
    let mut s = fade_demo();
    let overlay = clips(&s, TrackKind::Video, 1)[0];
    s.state.selection = vec![overlay];
    let before = Arc::clone(&s.project);
    let steps = s.history.undo.len();
    fade(&mut s, json!({})).unwrap();
    let after = Arc::clone(&s.project);
    assert!(*after != *before, "the press edits the project");
    assert_eq!(s.history.undo.len(), steps + 1, "two fades, one undo step");
    assert_eq!(s.history.undo.last().unwrap().0, "Fade In and Out");
    assert_eq!(s.state.selection, vec![overlay], "the clips stay selected for the next press");
    s.execute("edit.undo", json!({})).unwrap();
    assert!(*s.project == *before, "one undo takes all of it back");
    s.execute("edit.redo", json!({})).unwrap();
    assert!(*s.project == *after, "one redo brings it back");
}

#[test]
fn a_failing_step_puts_everything_back_and_says_what_failed() {
    let two = one_action(
        "two",
        "",
        r#"{"command":"edit.label","target":"selectedClips","params":{"label":"Violet"}},
           {"command":"effects.apply","target":"selectedClips","params":{"effect":"no such effect"}}"#,
    );
    let mut s = demo(&data_dir(&[("two", &two)]));
    let selection = vec![clips(&s, TrackKind::Video, 0)[1], clips(&s, TrackKind::Video, 0)[2]];
    s.state.selection = selection.clone();
    // a step to redo, so the history has both sides to keep
    s.execute("edit.label", json!({"label": "Mango"})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    let before = Arc::clone(&s.project);
    let (undo, redo) = (s.history.undo.len(), s.history.redo.len());
    let e = s.execute("plugins.run", json!({"plugin": "two"})).unwrap_err().to_string();
    assert!(Arc::ptr_eq(&before, &s.project), "the first step's label is taken back");
    assert_eq!((s.history.undo.len(), s.history.redo.len()), (undo, redo), "the history is as before");
    assert_eq!(s.state.selection, selection);
    assert!(e.contains("Test two"), "names the plug-in: {e}");
    assert!(e.contains("step 2"), "names the step: {e}");
    assert!(e.contains("Apply Effect"), "names the command by its label: {e}");
    assert!(e.contains("Nothing was changed"), "{e}");
}

#[test]
fn a_press_with_nothing_to_work_on_says_so_and_adds_no_undo_step() {
    let mut s = fade_demo();
    s.state.selection.clear();
    let steps = s.history.undo.len();
    let e = fade(&mut s, json!({})).unwrap_err().to_string();
    assert!(e.contains("select"), "{e}");
    assert_eq!(s.history.undo.len(), steps);
    // every checkbox off leaves nothing to do either
    s.state.selection = vec![clips(&s, TrackKind::Video, 1)[0]];
    assert!(fade(&mut s, json!({"fadeIn": false, "fadeOut": false})).is_err());
    assert_eq!(s.history.undo.len(), steps);
}

#[test]
fn the_fade_example_fades_only_edges_that_touch_no_other_clip() {
    let mut s = fade_demo();
    let (v1, a1) = (clips(&s, TrackKind::Video, 0), clips(&s, TrackKind::Audio, 0));
    let overlay = clips(&s, TrackKind::Video, 1)[0];
    // the overlay stands alone; the first clip of V1 and of A1 is free at its start and touches the second at its end
    s.state.selection = vec![overlay, v1[0], a1[0]];
    fade(&mut s, json!({"frames": 6})).unwrap();
    let on_overlay = transitions(&s, TrackKind::Video, 1);
    assert_eq!(on_overlay.len(), 2, "a fade in and a fade out: {on_overlay:?}");
    assert!(on_overlay.iter().any(|t| t.from.is_none() && t.to == Some(overlay)), "fade in");
    assert!(on_overlay.iter().any(|t| t.from == Some(overlay) && t.to.is_none()), "fade out");
    let rate = s.active_sequence().unwrap().settings.frame_rate;
    assert!(on_overlay.iter().all(|t| t.duration == rate.tick_of(6)), "as long as the Frames control says");
    let on_v1 = transitions(&s, TrackKind::Video, 0);
    assert_eq!(on_v1.len(), 1, "only the free start of the first clip: {on_v1:?}");
    assert!(on_v1[0].from.is_none() && on_v1[0].to == Some(v1[0]));
    let on_a1 = transitions(&s, TrackKind::Audio, 0);
    assert_eq!(on_a1.len(), 1, "the sound fades at the same free edge: {on_a1:?}");
    assert!(on_a1[0].from.is_none() && on_a1[0].to == Some(a1[0]));
    // Sound too off: the picture only
    let mut s = fade_demo();
    s.state.selection = vec![v1[0], a1[0]];
    fade(&mut s, json!({"sound": false})).unwrap();
    assert_eq!(transitions(&s, TrackKind::Video, 0).len(), 1);
    assert!(transitions(&s, TrackKind::Audio, 0).is_empty());
    // a second press with another length replaces the fade instead of adding one
    fade(&mut s, json!({"sound": false, "frames": 20})).unwrap();
    let again = transitions(&s, TrackKind::Video, 0);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].duration, rate.tick_of(20));
}

#[test]
fn several_touching_clips_selected_at_once_fade_at_the_outer_edges_only() {
    let mut s = fade_demo();
    let v1 = clips(&s, TrackKind::Video, 0);
    assert!(v1.len() >= 3, "the demo's V1 is a row of touching clips");
    s.state.selection = v1.clone();
    fade(&mut s, json!({"sound": false})).unwrap();
    let made = transitions(&s, TrackKind::Video, 0);
    assert_eq!(made.len(), 2, "the start of the first and the end of the last: {made:?}");
    assert!(made.iter().all(|t| t.from.is_none() || t.to.is_none()), "no dissolve between two clips");
    assert!(made.iter().any(|t| t.to == Some(v1[0])) && made.iter().any(|t| t.from == v1.last().copied()));
}

#[test]
fn also_between_touching_clips_dissolves_every_cut_once() {
    let mut s = fade_demo();
    let v1 = clips(&s, TrackKind::Video, 0);
    s.state.selection = v1.clone();
    let steps = s.history.undo.len();
    fade(&mut s, json!({"sound": false, "touching": true, "frames": 4})).unwrap();
    let made = transitions(&s, TrackKind::Video, 0);
    assert_eq!(made.len(), v1.len() + 1, "two outer fades and one dissolve per cut: {made:?}");
    for pair in v1.windows(2) {
        assert_eq!(made.iter().filter(|t| t.from == Some(pair[0]) && t.to == Some(pair[1])).count(), 1, "one dissolve between {pair:?}");
    }
    assert_eq!(s.history.undo.len(), steps + 1, "still one undo step");
}

#[test]
fn a_clip_shorter_than_both_fades_together_gets_both_and_they_do_not_cross() {
    let mut s = fade_demo();
    let overlay = clips(&s, TrackKind::Video, 1)[0];
    let (start, end, frames) = {
        let q = s.active_sequence().unwrap();
        let it = q.find_item(overlay).unwrap().1;
        (it.start, it.end(), q.settings.frame_rate.frame_at(it.duration))
    };
    assert!(frames >= 4, "the overlay has room for two fades");
    // each fade is asked to be three quarters of the clip, so the two together are longer than it
    let asked = frames * 3 / 4;
    s.state.selection = vec![overlay];
    fade(&mut s, json!({"frames": asked})).unwrap();
    let made = transitions(&s, TrackKind::Video, 1);
    assert_eq!(made.len(), 2, "{made:?}");
    let fade_in = made.iter().find(|t| t.to == Some(overlay)).unwrap();
    let fade_out = made.iter().find(|t| t.from == Some(overlay)).unwrap();
    assert!(fade_in.start >= start && fade_out.end() <= end, "both inside the clip");
    assert!(fade_in.end() <= fade_out.start, "the fade in ends before the fade out begins: {made:?}");
    assert!(fade_in.duration > Tick::ZERO && fade_out.duration > Tick::ZERO);
}

#[test]
fn a_clip_on_a_locked_track_fails_the_whole_press() {
    let mut s = fade_demo();
    let overlay = clips(&s, TrackKind::Video, 1)[0];
    let first = clips(&s, TrackKind::Video, 0)[0];
    s.edit("Lock", |p, st| {
        p.sequence_mut(st.active_sequence.unwrap()).unwrap().video_tracks[0].locked = true;
        Ok(())
    })
    .unwrap();
    s.state.selection = vec![overlay, first];
    let before = Arc::clone(&s.project);
    let e = fade(&mut s, json!({})).unwrap_err().to_string();
    assert!(Arc::ptr_eq(&before, &s.project), "the overlay's fades are taken back too");
    assert!(e.contains("lock"), "{e}");
}

#[test]
fn values_and_on_off_are_remembered_between_starts_and_reset_puts_the_defaults_back() {
    let dir = data_dir(&[(EXAMPLE_FOLDER, EXAMPLE_MANIFEST)]);
    let mut s = demo(&dir);
    let value =
        |list: &[Value], id: &str| plugin(list, EXAMPLE_FOLDER)["controls"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()["value"].clone();
    let list = listed(&mut s);
    let default_frames = value(&list, "frames");
    assert_eq!(value(&list, "touching"), json!(false), "Also between touching clips starts off");
    s.execute("plugins.setValues", json!({"plugin": FADE, "values": {"frames": 30, "touching": true}})).unwrap();
    s.execute("plugins.setEnabled", json!({"plugin": FADE, "enabled": false})).unwrap();
    assert!(dir.join(STATE_FILE).is_file());
    // values that do not fit their control are refused and change nothing
    for bad in [json!({"frames": -5}), json!({"frames": "many"}), json!({"touching": 3}), json!({"nobody": 1}), json!({"apply": true})] {
        assert!(s.execute("plugins.setValues", json!({"plugin": FADE, "values": bad})).is_err(), "{bad}");
    }
    // the next start reads them back
    let mut again = demo(&dir);
    let list = listed(&mut again);
    assert_eq!(value(&list, "frames"), json!(30));
    assert_eq!(value(&list, "touching"), json!(true));
    assert_eq!(plugin(&list, EXAMPLE_FOLDER)["enabled"], json!(false));
    // a plug-in that is turned off does not run
    again.state.selection = vec![clips(&again, TrackKind::Video, 1)[0]];
    let before = Arc::clone(&again.project);
    assert!(again.execute("plugins.run", json!({"plugin": FADE})).is_err());
    assert!(Arc::ptr_eq(&before, &again.project));
    again.execute("plugins.setEnabled", json!({"plugin": FADE, "enabled": true})).unwrap();
    again.execute("plugins.reset", json!({"plugin": FADE})).unwrap();
    let mut third = demo(&dir);
    let list = listed(&mut third);
    assert_eq!(value(&list, "frames"), default_frames);
    assert_eq!(value(&list, "touching"), json!(false));
    assert_eq!(plugin(&list, EXAMPLE_FOLDER)["enabled"], json!(true));
    // a garbled state file means defaults, not a failure
    std::fs::write(dir.join(STATE_FILE), "{ not json").unwrap();
    let mut fourth = demo(&dir);
    assert_eq!(value(&listed(&mut fourth), "frames"), default_frames);
}

#[test]
fn reload_reads_the_folder_again_and_drops_saved_values_that_no_longer_fit() {
    let narrow = |max: u32| {
        format!(r#"{{"schema":1,"id":"r","name":"R","controls":[{{"type":"slider","id":"amount","label":"Amount","min":0,"max":{max},"default":1}}]}}"#)
    };
    let dir = data_dir(&[("r", &narrow(100))]);
    let mut s = demo(&dir);
    s.execute("plugins.setValues", json!({"plugin": "r", "values": {"amount": 80}})).unwrap();
    std::fs::write(dir.join(FOLDER).join("r").join(MANIFEST_FILE), narrow(10)).unwrap();
    std::fs::create_dir_all(dir.join(FOLDER).join("s")).unwrap();
    std::fs::write(dir.join(FOLDER).join("s").join(MANIFEST_FILE), r#"{"schema":1,"id":"r","name":"Same id"}"#).unwrap();
    s.execute("plugins.reload", json!({})).unwrap();
    let list = listed(&mut s);
    assert_eq!(plugin(&list, "r")["controls"][0]["value"], json!(1), "80 no longer fits 0 to 10: the default shows");
    assert!(plugin(&list, "s")["error"].as_str().unwrap().contains("r"), "a second folder with the same id says so");
}

#[cfg(unix)]
#[test]
fn links_out_of_the_folder_are_not_followed() {
    let outside = tmp_dir("plugins-outside");
    std::fs::create_dir_all(outside.join("linked")).unwrap();
    let good = one_action("linked", "", r#"{"command":"edit.label","target":"selectedClips","params":{"label":"Violet"}}"#);
    std::fs::write(outside.join("linked").join(MANIFEST_FILE), &good).unwrap();
    let dir = data_dir(&[]);
    std::os::unix::fs::symlink(outside.join("linked"), dir.join(FOLDER).join("a-folder-link")).unwrap();
    std::fs::create_dir_all(dir.join(FOLDER).join("b-file-link")).unwrap();
    std::os::unix::fs::symlink(outside.join("linked").join(MANIFEST_FILE), dir.join(FOLDER).join("b-file-link").join(MANIFEST_FILE)).unwrap();
    // a hard link is a second name for the outside file: it is refused the same way
    std::fs::create_dir_all(dir.join(FOLDER).join("c-hard-link")).unwrap();
    std::fs::hard_link(outside.join("linked").join(MANIFEST_FILE), dir.join(FOLDER).join("c-hard-link").join(MANIFEST_FILE)).unwrap();
    let mut s = demo(&dir);
    // a clip is selected, so the run below fails only because the plug-in is not loaded
    s.state.selection = vec![clips(&s, TrackKind::Video, 0)[0]];
    let list = listed(&mut s);
    for linked in ["a-folder-link", "b-file-link", "c-hard-link"] {
        assert!(plugin(&list, linked)["error"].as_str().unwrap().contains("link"), "{linked}: {list:?}");
    }
    assert!(s.execute("plugins.run", json!({"plugin": "linked"})).is_err(), "the linked plug-in is not loaded");
}

#[test]
fn a_new_data_folder_gets_the_example_once() {
    let dir = tmp_dir("plugins-seed");
    Plugins::seed(&dir);
    let mut s = demo(&dir);
    let list = listed(&mut s);
    assert_eq!(list.len(), 1);
    assert!(list[0]["error"].is_null(), "the example loads: {list:?}");
    assert_eq!(list[0]["id"], json!(FADE));
    // deleted, it stays deleted
    std::fs::remove_dir_all(dir.join(FOLDER).join(EXAMPLE_FOLDER)).unwrap();
    Plugins::seed(&dir);
    s.execute("plugins.reload", json!({})).unwrap();
    assert!(listed(&mut s).is_empty());
    // a session without a data folder has no plug-ins and says so
    let mut bare = Session::default();
    let r = bare.execute("plugins.list", json!({})).unwrap();
    assert!(r["folder"].is_null() && r["plugins"].as_array().unwrap().is_empty());
}

#[test]
fn the_guide_teaches_manifests_that_load_and_names_every_allowed_command() {
    // the first example of the guide is a whole plug-in: it must load as written
    let example = GUIDE.split("```json").nth(1).and_then(|rest| rest.split("```").next()).expect("the guide has a JSON example");
    let m = manifest::Manifest::parse(example.as_bytes()).unwrap_or_else(|why| panic!("the guide's example does not load: {why}"));
    let mut s = demo(&data_dir(&[("guide", example)]));
    let clip = clips(&s, TrackKind::Video, 0)[0];
    s.state.selection = vec![clip];
    s.execute("plugins.run", json!({"plugin": m.id})).unwrap();
    for command in manifest::ALLOWED_COMMANDS {
        assert!(GUIDE.contains(&format!("`{command}`")), "the guide does not list {command}");
    }
    // and a new Plug-ins folder gets the guide beside the example
    let dir = tmp_dir("plugins-guide");
    Plugins::seed(&dir);
    assert_eq!(std::fs::read_to_string(dir.join(FOLDER).join(GUIDE_FILE)).unwrap(), GUIDE);
}

#[test]
fn a_press_that_changes_nothing_leaves_the_project_as_it_was_saved() {
    let mut s = fade_demo();
    s.saved_revision = s.revision;
    assert!(!s.is_dirty(), "premise: the project counts as saved");
    s.state.selection.clear();
    assert!(fade(&mut s, json!({})).is_err(), "nothing is selected");
    assert!(!s.is_dirty(), "a press without a selection is no change to save");
    s.state.selection = vec![clips(&s, TrackKind::Video, 1)[0]];
    assert!(fade(&mut s, json!({"fadeIn": false, "fadeOut": false})).is_err(), "nothing is asked for");
    assert!(!s.is_dirty(), "a press with nothing to do is no change to save");
    // a press that works is one
    fade(&mut s, json!({})).unwrap();
    assert!(s.is_dirty());
}

#[test]
fn a_reason_never_shows_more_than_a_short_clean_piece_of_the_manifest() {
    // an unknown key is quoted by the reader: 50,000 letters and a character that turns the text around
    let long_key = format!("{}\u{202E}evil", "k".repeat(50_000));
    let text = format!(r#"{{"schema":1,"id":"a","name":"A",{}:1}}"#, json!(long_key));
    let why = manifest::Manifest::parse(text.as_bytes()).unwrap_err();
    assert!(why.chars().count() <= 300, "the reason is {} characters long", why.chars().count());
    assert!(!why.contains('\u{202E}'), "the reason keeps a hidden character");
    // so is a wrong type
    let text = format!(r#"{{"schema":1,"id":"a","name":{{"x":{}}}}}"#, json!("n".repeat(50_000)));
    let why = manifest::Manifest::parse(text.as_bytes()).unwrap_err();
    assert!(why.chars().count() <= 300, "the reason is {} characters long", why.chars().count());
}

#[test]
fn parameter_names_and_texts_with_hidden_characters_are_refused() {
    let step = |params: Value| one_action("p", "", &json!({"command": "clip.rename", "target": "selectedClips", "params": params}).to_string());
    assert!(manifest::Manifest::parse(step(json!({"name": "Opening shot"})).as_bytes()).is_ok(), "premise: a plain name loads");
    for (what, params) in [
        ("a parameter name of 5,000 letters", json!({"n".repeat(5_000): "a"})),
        ("a parameter name with a hidden character", json!({"na\u{202E}me": "a"})),
        ("a parameter name with a control character", json!({"na\u{7}me": "a"})),
        ("a text that turns itself around", json!({"name": "shot\u{202E}vom.exe"})),
        ("a text with a control character", json!({"name": "shot\u{0}"})),
        ("a hidden character one level down", json!({"name": "ok", "more": {"deep": ["\u{200B}"]}})),
    ] {
        assert!(manifest::Manifest::parse(step(params).as_bytes()).is_err(), "{what} was accepted");
    }
}

#[test]
fn a_file_path_without_a_root_is_refused_where_no_free_text_belongs() {
    let step = |command: &str, params: Value| one_action("p", "", &json!({"command": command, "target": "selectedClips", "params": params}).to_string());
    // what names an effect, a parameter, a label or a setting is never a text with a separator, a folder step or a drive
    for path in ["Movies/secret.mov", "a\\b.mov", "..", ".", "C:a.mov", "~someone"] {
        let text = step("effects.apply", json!({"effect": path}));
        assert!(manifest::Manifest::parse(text.as_bytes()).is_err(), "`effect` took {path}");
        let text = step("edit.label", json!({"label": path}));
        assert!(manifest::Manifest::parse(text.as_bytes()).is_err(), "`label` took {path}");
    }
    // words are no path: a letter and a colon before a space, a "~" before words
    for words in ["Q: What now?", "~5 minutes"] {
        let text = step("effects.setParam", json!({"param": "text", "value": words}));
        assert!(manifest::Manifest::parse(text.as_bytes()).is_ok(), "the words `{words}` were refused as a value");
    }
    for path in ["C:a.mov", "C:", "~someone", "Movies/secret.mov"] {
        let text = step("effects.setParam", json!({"param": "text", "value": path}));
        assert!(manifest::Manifest::parse(text.as_bytes()).is_err(), "`value` took {path}");
    }
    // a clip's name and a marker's words stay free text
    for name in ["Intro / Outro", "Take 2: wide", "50% slower"] {
        let text = step("clip.rename", json!({"name": name}));
        assert!(manifest::Manifest::parse(text.as_bytes()).is_ok(), "the name `{name}` was refused");
    }
    // typed into a text control and put into such a parameter, it is refused at the press
    let typed = one_action(
        "typed",
        r#"{"type":"text","id":"t","label":"Effect"}"#,
        r#"{"command":"effects.apply","target":"selectedClips","params":{"effect":"{t}"}}"#,
    );
    let mut s = demo(&data_dir(&[("typed", &typed)]));
    s.state.selection = vec![clips(&s, TrackKind::Video, 0)[0]];
    let before = Arc::clone(&s.project);
    let e = s.execute("plugins.run", json!({"plugin": "typed", "values": {"t": "Movies/secret.mov"}})).unwrap_err().to_string();
    assert!(e.contains("path"), "{e}");
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn a_typed_value_with_braces_is_used_as_typed() {
    let controls = r#"{"type":"text","id":"a","label":"A"},{"type":"text","id":"b","label":"B"}"#;
    let rename = |name: &str| json!({"command": "clip.rename", "target": "selectedClips", "params": {"name": name}}).to_string();
    let ab = one_action("ab", controls, &rename("{a}-{b}"));
    let ba = one_action("ba", controls, &rename("{b}-{a}"));
    let whole = one_action("whole", controls, &rename("{a}"));
    let mut s = demo(&data_dir(&[("ab", &ab), ("ba", &ba), ("whole", &whole)]));
    let clip = clips(&s, TrackKind::Video, 0)[0];
    // a control's text that reads like a placeholder of the other control
    let (a, b) = ("{b}{b}", "Q");
    // the text comes out as typed, whatever the order of the placeholders in the step
    for (id, wanted) in [("ab", format!("{a}-{b}")), ("ba", format!("{b}-{a}")), ("whole", a.to_string())] {
        s.state.selection = vec![clip];
        s.execute("plugins.run", json!({"plugin": id, "values": {"a": a, "b": b}})).unwrap();
        let name = s.active_sequence().unwrap().find_item(clip).unwrap().1.name.clone();
        assert_eq!(name, wanted, "`{id}` put the typed text in as it was typed");
    }
}

#[test]
fn a_press_is_its_own_undo_step_even_when_a_step_asks_to_join_the_last_one() {
    let turn = one_action("turn", "", r#"{"command":"effects.setParam","target":"selectedClips","params":{"param":"rotation","value":20,"merge":true}}"#);
    let mut s = demo(&data_dir(&[("turn", &turn)]));
    let clip = clips(&s, TrackKind::Video, 0)[0];
    s.state.selection = vec![clip];
    // the user's own drag of the same value, left open for more of the same drag
    s.execute("effects.setParam", json!({"clip": clip.0, "param": "rotation", "value": 10, "merge": true})).unwrap();
    let (dragged, steps) = (Arc::clone(&s.project), s.history.undo.len());
    s.execute("plugins.run", json!({"plugin": "turn"})).unwrap();
    assert!(*s.project != *dragged, "premise: the press changes the value");
    assert_eq!(s.history.undo.len(), steps + 1, "the press has its own undo step");
    let pressed = Arc::clone(&s.project);
    // and a drag after the press does not join the press
    s.execute("effects.setParam", json!({"clip": clip.0, "param": "rotation", "value": 30, "merge": true})).unwrap();
    assert_eq!(s.history.undo.len(), steps + 2, "the next drag has its own undo step");
    s.execute("edit.undo", json!({})).unwrap();
    assert!(*s.project == *pressed, "one undo takes the later drag back");
    s.execute("edit.undo", json!({})).unwrap();
    assert!(*s.project == *dragged, "the next undo takes the press back and leaves the first drag");
}

/// A value that could not be saved is written at the next try, also when that try sends the same value again.
#[test]
fn a_value_that_could_not_be_saved_is_saved_at_the_next_try() {
    let dir = data_dir(&[(EXAMPLE_FOLDER, EXAMPLE_MANIFEST)]);
    let mut s = demo(&dir);
    // a folder stands where the file is written first
    let blocked = dir.join(format!("{STATE_FILE}.tmp"));
    std::fs::create_dir(&blocked).unwrap();
    let set = json!({"plugin": FADE, "values": {"frames": 9}});
    assert!(s.execute("plugins.setValues", set.clone()).is_err(), "premise: the save fails");
    std::fs::remove_dir(&blocked).unwrap();
    s.execute("plugins.setValues", set).unwrap();
    let mut again = demo(&dir);
    again.plugins.set_dir(&dir);
    assert_eq!(plugin(again.plugins.list()["plugins"].as_array().unwrap(), EXAMPLE_FOLDER)["controls"][0]["value"], json!(9), "the value is on disk");
}

#[test]
fn the_list_is_built_once_until_something_in_it_changes() {
    let mut s = fade_demo();
    let first = s.plugins.list();
    assert!(Arc::ptr_eq(&first, &s.plugins.list()), "asked twice, built once");
    s.execute("plugins.setValues", json!({"plugin": FADE, "values": {"frames": 9}})).unwrap();
    let second = s.plugins.list();
    assert!(!Arc::ptr_eq(&first, &second), "a new value is a new list");
    assert_eq!(plugin(second["plugins"].as_array().unwrap(), EXAMPLE_FOLDER)["controls"][0]["value"], json!(9), "{second}");
    s.execute("plugins.setEnabled", json!({"plugin": FADE, "enabled": false})).unwrap();
    assert_eq!(plugin(s.plugins.list()["plugins"].as_array().unwrap(), EXAMPLE_FOLDER)["enabled"], json!(false));
    s.execute("plugins.reset", json!({"plugin": FADE})).unwrap();
    assert_ne!(plugin(s.plugins.list()["plugins"].as_array().unwrap(), EXAMPLE_FOLDER)["controls"][0]["value"], json!(9));
    let before_reload = s.plugins.list();
    s.execute("plugins.reload", json!({})).unwrap();
    assert!(!Arc::ptr_eq(&before_reload, &s.plugins.list()), "Reload reads again");
}

#[test]
fn a_value_that_is_already_stored_does_not_write_the_file_again() {
    let dir = data_dir(&[(EXAMPLE_FOLDER, EXAMPLE_MANIFEST)]);
    let mut s = demo(&dir);
    let file = dir.join(STATE_FILE);
    s.execute("plugins.setValues", json!({"plugin": FADE, "values": {"frames": 9}})).unwrap();
    let written = std::fs::read(&file).unwrap();
    // the file is taken away: a second write would bring it back
    std::fs::remove_file(&file).unwrap();
    s.execute("plugins.setValues", json!({"plugin": FADE, "values": {"frames": 9}})).unwrap();
    assert!(!file.exists(), "the same value was written again");
    s.execute("plugins.setValues", json!({"plugin": FADE, "values": {"frames": 10}})).unwrap();
    assert_ne!(std::fs::read(&file).unwrap(), written, "a new value is written");
}

/// The Plug-ins panel names its parts after the plug-in: `plugins.<plug-in>.enabled` and `.reset` are its switch and
/// its Reset button, `plugins.search`, `.reload`, `.openFolder` and `.broken.<folder>` are the panel's own. A manifest
/// cannot take one of those names, for a control or for itself: two parts with one name could not be told apart by a
/// script, and a press meant for Reset would run the plug-in's own button.
#[test]
fn ids_that_would_name_a_part_of_the_panel_are_refused() {
    const STEP: &str = r#"{"command":"edit.label","target":"selectedClips","params":{"label":"Violet"}}"#;
    // a dot in a control id: `plugins.a.b.enabled` would be the switch of plug-in `a.b` and a control of plug-in `a`
    for control in ["enabled", "reset", "b.enabled"] {
        let text = one_action("fine", &format!(r#"{{"type":"checkbox","id":"{control}","label":"Loud"}}"#), STEP);
        let e = manifest::Manifest::parse(text.as_bytes()).err().unwrap_or_else(|| panic!("a control named `{control}` was accepted"));
        assert!(e.contains(control), "the reason names the id: {e}");
    }
    for plugin in ["search", "reload", "openFolder", "broken", "broken.mine"] {
        let e = manifest::Manifest::parse(one_action(plugin, "", STEP).as_bytes()).err().unwrap_or_else(|| panic!("a plug-in named `{plugin}` was accepted"));
        assert!(e.contains(plugin), "the reason names the id: {e}");
    }
    // ids that only look alike are fine, and so is a dot in a plug-in's own id
    let fine = one_action("me.broken-search", r#"{"type":"checkbox","id":"enabled2","label":"Loud"}"#, STEP);
    assert!(manifest::Manifest::parse(fine.as_bytes()).is_ok());
}

/// A dot in a plug-in id is fine, but not one that makes the id the name of a part of another plug-in: `col.x` would
/// be the section of `col.x` and the control `x` of `col`, `col.enabled` the section of one and the switch of the other.
#[test]
fn plugin_ids_never_take_the_automation_key_of_another_plugin() {
    const STEP: &str = r#"{"command":"edit.label","target":"selectedClips","params":{"label":"Violet"}}"#;
    let col = one_action("col", r#"{"type":"checkbox","id":"x","label":"Loud"}"#, STEP);
    let col_x = one_action("col.x", "", STEP);
    let col_enabled = one_action("col.enabled", "", STEP);
    let col_reset = one_action("col.reset", "", STEP);
    let col_go = one_action("col.go.picker", "", STEP);
    let other = one_action("col.other", "", STEP);
    let dir = data_dir(&[
        (EXAMPLE_FOLDER, EXAMPLE_MANIFEST),
        ("col_a", &col),
        ("col_b", &col_x),
        ("col_c", &col_enabled),
        ("col_d", &col_reset),
        ("col_e", &col_go),
        ("col_f", &other),
    ]);
    let mut s = demo(&dir);
    let list = listed(&mut s);
    // every part the panel names after a working plug-in, as the panel builds it
    let mut keys = Vec::new();
    for p in list.iter().filter(|p| p["error"].is_null()) {
        let id = p["id"].as_str().unwrap();
        keys.push(format!("plugins.{id}"));
        keys.extend(["enabled", "reset"].map(|part| format!("plugins.{id}.{part}")));
        keys.extend(p["controls"].as_array().unwrap().iter().map(|c| format!("plugins.{id}.{}", c["id"].as_str().unwrap())));
    }
    let mut unique = keys.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), keys.len(), "two parts of the panel share a name: {keys:?}");
    for folder in ["col_b", "col_c", "col_d", "col_e"] {
        let why = plugin(&list, folder)["error"].as_str().unwrap_or_else(|| panic!("the plug-in in `{folder}` was loaded: {list:?}"));
        assert!(why.contains("`col`") && why.contains("col_a"), "the reason names the other plug-in and its folder: {why}");
    }
    // the first one, an id with a dot that names no part, and the example still load
    for folder in ["col_a", "col_f", EXAMPLE_FOLDER] {
        assert!(plugin(&list, folder)["error"].is_null(), "the plug-in in `{folder}` was refused: {list:?}");
    }
}

/// A Plug-ins folder that is itself a link is not read, and the list says why: an empty list alone reads as "no
/// plug-ins yet", with advice that cannot work.
#[cfg(unix)]
#[test]
fn a_plug_ins_folder_that_is_a_link_is_not_read_and_says_so() {
    let good = one_action("linked", "", r#"{"command":"edit.label","target":"selectedClips","params":{"label":"Violet"}}"#);
    let outside = data_dir(&[("linked", &good)]);
    let dir = tmp_dir("plugins-root-link");
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(outside.join(FOLDER), dir.join(FOLDER)).unwrap();
    let mut s = demo(&dir);
    let list = s.execute("plugins.list", json!({})).unwrap();
    assert_eq!(list["plugins"], json!([]), "nothing behind the link is loaded: {list}");
    assert!(list["folderError"].as_str().is_some_and(|why| why.contains("link")), "the list says why it is empty: {list}");
    // a real folder has no such reason
    let real = demo(&outside).execute("plugins.list", json!({})).unwrap();
    assert!(real["folderError"].is_null() && real["plugins"].as_array().is_some_and(|p| p.len() == 1), "{real}");
}

/// Each `{id}` is filled in once with its control's value, and a value is never searched again: text defaults that
/// hold each other's placeholders cannot grow the text with every placeholder until it eats the memory.
#[test]
fn a_filled_text_is_built_in_one_pass_and_never_grows_past_the_limit() {
    let fill = |repeats: usize| {
        let (a, b) = ("{b}".repeat(repeats), "{a}".repeat(repeats));
        let controls = format!(r#"{{"type":"text","id":"a","label":"A","default":"{a}"}},{{"type":"text","id":"b","label":"B","default":"{b}"}}"#);
        let text = one_action("loop", &controls, r#"{"command":"clip.rename","target":"selectedClips","params":{"name":"{a}{b}"}}"#);
        let m = manifest::Manifest::parse(text.as_bytes()).unwrap();
        (a + &b, m.actions[0].steps[0].fill(&m.defaults()))
    };
    let (joined, short) = fill(10);
    assert_eq!(short.unwrap()["name"], json!(joined), "each value is put in once, as it is");
    let (joined, long) = fill(300);
    assert!(joined.chars().count() > manifest::MAX_TEXT);
    let why = long.unwrap_err();
    assert!(why.contains(&manifest::MAX_TEXT.to_string()), "a text past the limit is refused: {why}");
}
