//! Selecting a gap between clips and closing it with Delete / Backspace / Ripple Delete (#648, #668):
//! `timeline.selectGap` selects the empty time on one track, `edit.clear` and `edit.rippleDelete`
//! close it as one "Ripple Delete" undo step.

use filmcraft_project::ClipId;
use filmcraft_time::Tick;
use serde_json::json;

use crate::{GapSelection, Session};

fn range(s: &Session, c: ClipId) -> (Tick, Tick) {
    s.active_sequence().unwrap().find_item(c).map(|(_, i)| (i.start, i.end())).unwrap()
}

/// Two 48-frame clips (pictures on V1, linked sounds on A1) placed at `frames`.
fn two_clips(s: &mut Session, frames: [i64; 2]) -> [(ClipId, ClipId); 2] {
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.execute("file.newSequence", json!({"name": "Gaps", "video": 1, "audio": 1})).unwrap();
    let rate = s.sequence_rate();
    let item = s.project.items.values().find(|i| i.has_video() && i.has_audio() && i.as_media().is_some()).map(|i| i.id).unwrap();
    for f in frames {
        s.execute("timeline.place", json!({"item": item.0, "frame": f, "sourceIn": rate.tick_of(48).0, "duration": rate.tick_of(48).0})).unwrap();
    }
    s.execute("edit.deselectAll", json!({})).unwrap();
    let q = s.active_sequence().unwrap();
    [0, 1].map(|n| (q.video_tracks[0].items[n].id, q.audio_tracks[0].items[n].id))
}

#[test]
fn clicking_between_two_clips_selects_the_gap_and_delete_closes_it() {
    let mut s = Session::default();
    let [(picture1, _), (picture2, sound2)] = two_clips(&mut s, [0, 96]);
    let rate = s.sequence_rate();
    let f = |n: i64| rate.tick_of(n);
    let (f48, f60, f96) = (f(48), f(60), f(96));
    s.execute("timeline.select", json!({"clips": [picture1.0]})).unwrap();
    let before = s.project.clone();

    let r = s.execute("timeline.selectGap", json!({"track": "V1", "time": f60.0})).unwrap();
    assert_eq!(r, json!({"track": s.active_sequence().unwrap().video_tracks[0].id.0, "start": f48.0, "end": f96.0}));
    assert!(s.state.selection.is_empty(), "the gap replaces the clip selection");
    assert!(s.is_enabled("edit.clear") && s.is_enabled("edit.rippleDelete"), "Delete and Ripple Delete apply to the gap");

    // Delete / Backspace
    s.execute("edit.clear", json!({})).unwrap();
    assert_eq!(range(&s, picture2), (f48, f96), "the next clip moves up into the gap");
    assert_eq!(range(&s, sound2), (f48, f96), "and its sound with it");
    assert_eq!(range(&s, picture1).0, Tick::ZERO, "the clip before stays");
    assert!(s.state.gap_selection.is_none(), "the gap is gone");
    s.active_sequence().unwrap().check().unwrap();

    assert_eq!(s.undo().as_deref(), Some("Ripple Delete"), "one undo step");
    assert_eq!(*s.project, *before);
}

#[test]
fn ripple_delete_closes_a_selected_gap_too() {
    let mut s = Session::default();
    let [_, (picture2, _)] = two_clips(&mut s, [0, 96]);
    let rate = s.sequence_rate();
    let f = |n: i64| rate.tick_of(n);
    s.execute("timeline.selectGap", json!({"track": "A1", "frame": 50})).unwrap();
    s.execute("edit.rippleDelete", json!({})).unwrap();
    assert_eq!(range(&s, picture2).0, f(48));
}

#[test]
fn the_empty_time_before_the_first_clip_is_a_gap() {
    let mut s = Session::default();
    let [(picture1, _), (picture2, _)] = two_clips(&mut s, [24, 72]);
    let rate = s.sequence_rate();
    let f = |n: i64| rate.tick_of(n);
    let r = s.execute("timeline.selectGap", json!({"track": "V1", "frame": 5})).unwrap();
    assert_eq!((r["start"].clone(), r["end"].clone()), (json!(0), json!(f(24).0)));
    s.execute("edit.clear", json!({})).unwrap();
    assert_eq!((range(&s, picture1).0, range(&s, picture2).0), (Tick::ZERO, f(48)));
}

#[test]
fn empty_time_after_the_last_clip_is_not_a_gap() {
    let mut s = Session::default();
    two_clips(&mut s, [0, 96]);
    assert!(s.execute("timeline.selectGap", json!({"track": "V1", "frame": 400})).is_err());
    assert!(s.execute("timeline.selectGap", json!({"track": "V1", "frame": 10})).is_err(), "inside a clip");
    assert!(s.state.gap_selection.is_none());
    assert!(!s.is_enabled("edit.clear"), "nothing to delete");
}

#[test]
fn selecting_a_clip_or_deselecting_all_drops_the_gap() {
    let mut s = Session::default();
    let [(picture1, _), _] = two_clips(&mut s, [0, 96]);
    s.execute("timeline.selectGap", json!({"track": "V1", "frame": 60})).unwrap();
    s.execute("timeline.select", json!({"clips": [picture1.0]})).unwrap();
    assert!(s.state.gap_selection.is_none());
    s.execute("timeline.selectGap", json!({"track": "V1", "frame": 60})).unwrap();
    s.execute("edit.deselectAll", json!({})).unwrap();
    assert!(s.state.gap_selection.is_none());
}

/// An edit that fills the gap leaves no gap selected; Delete then removes nothing it should not.
#[test]
fn an_edit_that_changes_the_gap_drops_it() {
    let mut s = Session::default();
    let [(picture1, _), (picture2, _)] = two_clips(&mut s, [0, 96]);
    let rate = s.sequence_rate();
    let f = |n: i64| rate.tick_of(n);
    s.execute("timeline.selectGap", json!({"track": "V1", "frame": 60})).unwrap();
    s.execute("timeline.trim", json!({"clip": picture1.0, "edge": "out", "mode": "regular", "deltaFrames": 12})).unwrap();
    assert!(s.state.gap_selection.is_none(), "the gap changed");
    assert!(s.execute("edit.clear", json!({})).is_err());
    assert_eq!(range(&s, picture2).0, f(96), "nothing moved");
}

/// A stale selection (set from outside, as the control channel can) is refused, not acted on.
#[test]
fn a_stale_gap_is_refused() {
    let mut s = Session::default();
    let [_, (picture2, _)] = two_clips(&mut s, [0, 96]);
    let rate = s.sequence_rate();
    let f = |n: i64| rate.tick_of(n);
    let track = s.active_sequence().unwrap().video_tracks[0].id;
    s.state.gap_selection = Some(GapSelection { track, range: filmcraft_time::TimeRange::from_bounds(f(10), f(20)) });
    assert!(s.execute("edit.clear", json!({})).is_err());
    assert!(s.state.gap_selection.is_none());
    assert_eq!(range(&s, picture2).0, f(96));
}

#[test]
fn a_gap_on_a_locked_track_cannot_be_selected_or_closed() {
    let mut s = Session::default();
    let [_, (picture2, _)] = two_clips(&mut s, [0, 96]);
    let rate = s.sequence_rate();
    let f = |n: i64| rate.tick_of(n);
    s.execute("timeline.setTrack", json!({"track": "V1", "locked": true})).unwrap();
    assert!(s.execute("timeline.selectGap", json!({"track": "V1", "frame": 60})).is_err());
    // Sequence ▸ Close Gap moved the other tracks while the locked one stayed put
    assert!(s.execute("sequence.closeGap", json!({"track": "V1", "frame": 60})).is_err());
    assert_eq!(range(&s, picture2).0, f(96));
    let sound2 = s.active_sequence().unwrap().audio_tracks[0].items[1].id;
    assert_eq!(range(&s, sound2).0, f(96), "the unlocked sound stays in sync");
}

#[test]
fn hostile_select_gap_parameters_are_errors() {
    let mut s = Session::default();
    assert!(s.execute("timeline.selectGap", json!({"track": "V1", "frame": 1})).is_err(), "no sequence");
    two_clips(&mut s, [0, 96]);
    for p in [
        json!({}),
        json!({"track": "V1"}),
        json!({"frame": 60}),
        json!({"track": "V99", "frame": 60}),
        json!({"track": 999_999, "frame": 60}),
        json!({"track": "V1", "time": i64::MAX}),
        json!({"track": "V1", "time": i64::MIN}),
        json!({"track": "V1", "frame": i64::MAX}),
        json!({"track": "V1", "seconds": f64::MAX}),
        json!({"track": [], "frame": "x"}),
    ] {
        let _ = s.execute("timeline.selectGap", p);
    }
    assert!(s.state.gap_selection.is_none());
}

#[test]
fn the_gap_selection_is_part_of_the_ui_state() {
    let mut s = Session::default();
    two_clips(&mut s, [0, 96]);
    s.execute("timeline.selectGap", json!({"track": "V1", "frame": 60})).unwrap();
    let v = serde_json::to_value(&s.state).unwrap();
    let back: crate::EditorState = serde_json::from_value(v).unwrap();
    assert_eq!(back.gap_selection, s.state.gap_selection);
}

#[test]
fn close_gap_is_available_for_custom_shortcuts() {
    let mut s = Session::default();
    let rows = s.execute("shortcuts.list", json!({"query":"Close Gap"})).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["id"], "sequence.closeGap");
    assert!(rows[0]["shortcuts"].as_array().unwrap().is_empty(), "no new default binding");
    s.execute("shortcuts.set", json!({"command":"sequence.closeGap","keys":"Alt+Shift+F8"})).unwrap();
    assert_eq!(s.shortcuts.primary("sequence.closeGap").as_deref(), Some("Alt+Shift+F8"));
}

#[test]
fn close_gap_without_params_closes_selected_gap_in_one_undo_step() {
    let mut s = Session::default();
    let [(first, _), (second, sound)] = two_clips(&mut s, [0, 96]);
    let frame = s.sequence_rate().tick_of(48);
    s.execute("timeline.selectGap", json!({"track":"V1","frame":60})).unwrap();
    let before = serde_json::to_value(&s.project).unwrap();
    let undo = s.history.undo.len();
    assert_eq!(s.execute("sequence.closeGap", json!({})).unwrap(), serde_json::Value::Null);
    assert_eq!(range(&s, first).0, Tick::ZERO);
    assert_eq!(range(&s, second).0, frame);
    assert_eq!(range(&s, sound).0, frame);
    assert!(s.state.gap_selection.is_none());
    assert_eq!(s.history.undo.len(), undo + 1);
    let after = serde_json::to_value(&s.project).unwrap();
    s.undo();
    assert_eq!(serde_json::to_value(&s.project).unwrap(), before);
    s.redo();
    assert_eq!(serde_json::to_value(&s.project).unwrap(), after);
}

#[test]
fn close_gap_rejects_invalid_context_and_explicit_parameters_without_editing() {
    let mut s = Session::default();
    two_clips(&mut s, [0, 96]);
    let before = s.project.clone();
    let undo = s.history.undo.len();
    s.execute("timeline.selectGap", json!({"track":"V1","frame":60})).unwrap();
    for params in [json!({"track":null}), json!({"track":false}), json!({"track":"V99","frame":60}), json!({"time":1})] {
        assert!(s.execute("sequence.closeGap", params).is_err(), "invalid explicit requests must not fall back to the selected gap");
        assert!(std::sync::Arc::ptr_eq(&before, &s.project));
        assert_eq!(s.history.undo.len(), undo);
    }
    let selected = s.state.gap_selection.unwrap();
    s.state.gap_selection.as_mut().unwrap().range.duration += Tick(1);
    assert!(s.execute("sequence.closeGap", json!({})).is_err(), "a stale span cannot close a different gap");
    assert!(s.state.gap_selection.is_none());
    assert!(std::sync::Arc::ptr_eq(&before, &s.project));
    assert_eq!(s.history.undo.len(), undo);
    s.execute("timeline.setTrack", json!({"track":"V1","locked":true})).unwrap();
    s.state.gap_selection = Some(selected);
    let before = s.project.clone();
    let undo = s.history.undo.len();
    assert!(s.execute("sequence.closeGap", json!({})).is_err(), "locking a selected gap must protect both picture and sound");
    assert!(std::sync::Arc::ptr_eq(&before, &s.project));
    assert_eq!(s.history.undo.len(), undo);
}

/// 48-frame clips (pictures on V1, linked sounds on A1) placed at `frames`, in that order.
fn clips_at(s: &mut Session, frames: &[i64]) -> Vec<(ClipId, ClipId)> {
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.execute("file.newSequence", json!({"name": "Gaps", "video": 1, "audio": 1})).unwrap();
    let rate = s.sequence_rate();
    let item = s.project.items.values().find(|i| i.has_video() && i.has_audio() && i.as_media().is_some()).map(|i| i.id).unwrap();
    for f in frames {
        s.execute("timeline.place", json!({"item": item.0, "frame": f, "sourceIn": rate.tick_of(48).0, "duration": rate.tick_of(48).0})).unwrap();
    }
    s.execute("edit.deselectAll", json!({})).unwrap();
    let q = s.active_sequence().unwrap();
    (0..frames.len()).map(|n| (q.video_tracks[0].items[n].id, q.audio_tracks[0].items[n].id)).collect()
}

/// #1986: Sequence ▸ Close Gap with no gap selected closes every gap in the sequence, on picture and
/// sound alike, in one undo step (Premiere's Close Gap).
#[test]
fn close_gap_without_a_selected_gap_closes_every_gap_in_one_undo_step() {
    let mut s = Session::default();
    let clips = clips_at(&mut s, &[24, 96, 200]);
    let rate = s.sequence_rate();
    let at = |f: i64| rate.tick_of(f);
    let (zero, f48, f96) = (Tick::ZERO, at(48), at(96));
    let before = serde_json::to_value(&s.project).unwrap();
    let undo = s.history.undo.len();
    let r = s.execute("sequence.closeGap", json!({})).unwrap();
    assert_eq!(r["gaps"], json!(3), "the leading gap and the two between the clips: {r}");
    for ((picture, sound), start) in clips.iter().zip([zero, f48, f96]) {
        assert_eq!(range(&s, *picture).0, start);
        assert_eq!(range(&s, *sound).0, start, "sound stays with its picture");
    }
    assert_eq!(s.history.undo.len(), undo + 1, "one undo step");
    s.undo();
    assert_eq!(serde_json::to_value(&s.project).unwrap(), before);
}

/// With In and Out set, only the gaps that lie between them close.
#[test]
fn close_gap_without_a_selected_gap_only_closes_gaps_between_in_and_out() {
    let mut s = Session::default();
    let clips = clips_at(&mut s, &[0, 96, 200]);
    let rate = s.sequence_rate();
    let at = |f: i64| rate.tick_of(f);
    s.execute("markers.markIn", json!({"time": at(140).0})).unwrap();
    s.execute("markers.markOut", json!({"time": at(260).0})).unwrap();
    let r = s.execute("sequence.closeGap", json!({})).unwrap();
    assert_eq!(r["gaps"], json!(1), "{r}");
    assert_eq!(range(&s, clips[0].0).0, Tick::ZERO);
    assert_eq!(range(&s, clips[1].0).0, at(96), "the gap before In stays");
    assert_eq!(range(&s, clips[2].0).0, at(144), "the gap between In and Out closed");
}

/// Nothing to close, or a locked track that would be left behind: an error and no edit.
#[test]
fn close_gap_without_a_selected_gap_refuses_without_editing() {
    let mut s = Session::default();
    clips_at(&mut s, &[0, 48]);
    let before = s.project.clone();
    let undo = s.history.undo.len();
    assert!(s.execute("sequence.closeGap", json!({})).is_err(), "no gaps");
    assert!(std::sync::Arc::ptr_eq(&before, &s.project));
    assert_eq!(s.history.undo.len(), undo);

    let mut s = Session::default();
    clips_at(&mut s, &[0, 96]);
    s.execute("timeline.setTrack", json!({"track":"A1","locked":true})).unwrap();
    let before = s.project.clone();
    let undo = s.history.undo.len();
    assert!(s.execute("sequence.closeGap", json!({})).is_err(), "A1 is locked and has a clip after the gap");
    assert!(std::sync::Arc::ptr_eq(&before, &s.project));
    assert_eq!(s.history.undo.len(), undo);
}

/// #2960, #3991: a sync-locked track with a clip across the gap (the demo project's music bed) stopped the gap closing.
/// It stays put now, and only clips that would land on each other stop it: Ripple Delete is then greyed out with
/// the reason, and works once that track's sync lock is off.
#[test]
fn a_gap_closes_past_a_clip_across_it_and_greys_out_when_clips_would_collide() {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.execute("file.newSequence", json!({"name": "Gaps", "video": 2, "audio": 1})).unwrap();
    let rate = s.sequence_rate();
    // pictures only, so V2's clip brings no sound onto A1 under the gap
    let item = s.project.items.values().find(|i| i.has_video() && !i.has_audio() && i.as_media().is_some()).map(|i| i.id).unwrap();
    let place = |s: &mut Session, track: &str, frame: i64| {
        let dur = rate.tick_of(48).0;
        s.execute("timeline.place", json!({"item": item.0, "track": track, "frame": frame, "sourceIn": 0, "duration": dur})).unwrap();
        s.execute("edit.deselectAll", json!({})).unwrap();
    };
    let starts =
        |s: &Session, track: usize| -> Vec<i64> { s.active_sequence().unwrap().video_tracks[track].items.iter().map(|i| rate.frame_at(i.start)).collect() };
    for (track, f) in [("V1", 0), ("V1", 96), ("V2", 24)] {
        place(&mut s, track, f);
    }
    s.execute("timeline.selectGap", json!({"track": "V1", "frame": 60})).unwrap();
    assert!(s.is_enabled("edit.clear"));
    s.execute("edit.rippleDelete", json!({})).unwrap();
    assert_eq!((starts(&s, 0), starts(&s, 1)), (vec![0, 48], vec![24]), "the gap closed, the clip across it stayed");
    s.execute("edit.undo", json!({})).unwrap();

    // V2's next clip starts right after the one across the gap: it would land on it
    place(&mut s, "V2", 72);
    s.execute("timeline.selectGap", json!({"track": "V1", "frame": 60})).unwrap();
    let why = crate::find_command("edit.rippleDelete").map(|c| (c.enabled)(&s)).unwrap().unwrap_err();
    assert!(why.contains("V2") && why.contains("Sync Lock"), "the reason names the track in the way: {why}");
    assert!(!s.is_enabled("edit.clear"), "Delete on the gap is greyed out too");

    s.execute("timeline.setTrack", json!({"track": "V2", "syncLock": false})).unwrap();
    assert!(s.is_enabled("edit.rippleDelete"));
    s.execute("edit.rippleDelete", json!({})).unwrap();
    assert_eq!((starts(&s, 0), starts(&s, 1)), (vec![0, 48], vec![24, 72]), "V2, not sync-locked, stays put");
}

/// A 24-frame caption on a new caption track, starting at `frame`. The new caption is left deselected.
fn caption_at(s: &mut Session, frame: i64) -> ClipId {
    let track = s.execute("captions.newTrack", json!({})).unwrap()["track"].as_u64().unwrap();
    let id = s.execute("captions.add", json!({"track": track, "frame": frame, "durationSeconds": 1.0, "text": "words"})).unwrap()["caption"].as_u64().unwrap();
    s.execute("edit.deselectAll", json!({})).unwrap();
    ClipId(id)
}

fn caption_start(s: &Session, c: ClipId) -> Tick {
    s.active_sequence().unwrap().find_caption(c).unwrap().1.start
}

#[test]
fn every_way_of_closing_a_gap_moves_the_caption_with_its_clip_in_one_step() {
    for (command, params) in
        [("edit.clear", json!({})), ("edit.rippleDelete", json!({})), ("sequence.closeGap", json!({})), ("sequence.closeGap", json!({"track":"V1","frame":60}))]
    {
        let mut s = Session::default();
        let [_, (picture, _)] = two_clips(&mut s, [0, 96]);
        let caption = caption_at(&mut s, 100);
        s.execute("timeline.selectGap", json!({"track":"V1","frame":60})).unwrap();
        let before = s.project.clone();
        let undo = s.history.undo.len();
        s.execute(command, params).unwrap();
        let f = |n: i64| s.sequence_rate().tick_of(n);
        assert_eq!((range(&s, picture).0, caption_start(&s, caption)), (f(48), f(52)), "{command}");
        assert_eq!(s.history.undo.len(), undo + 1);
        s.undo();
        assert_eq!(*s.project, *before, "one undo step");
    }
}

#[test]
fn a_caption_removed_with_its_gap_leaves_the_selection() {
    let mut s = Session::default();
    two_clips(&mut s, [0, 96]);
    let caption = caption_at(&mut s, 60);
    s.execute("captions.select", json!({"captions":[caption.0]})).unwrap();
    s.execute("sequence.closeGap", json!({"track":"V1","frame":50})).unwrap();
    assert!(s.active_sequence().unwrap().find_caption(caption).is_none());
    assert!(s.state.caption_selection.is_empty());
}

/// Close Gap with nothing selected follows the same rule for caption tracks as a ripple delete.
#[test]
fn closing_every_gap_leaves_locked_and_unsynced_caption_tracks_in_place() {
    let mut s = Session::default();
    two_clips(&mut s, [0, 96]);
    let [synced, locked, unsynced] = [(); 3].map(|_| caption_at(&mut s, 100));
    let track = |s: &Session, c: ClipId| s.active_sequence().unwrap().find_caption(c).unwrap().0.0;
    let id = track(&s, locked);
    s.execute("captions.setTrack", json!({"track": id, "locked": true})).unwrap();
    let id = track(&s, unsynced);
    s.execute("captions.setTrack", json!({"track": id, "syncLock": false})).unwrap();
    s.execute("sequence.closeGap", json!({})).unwrap();
    let f = |n: i64| s.sequence_rate().tick_of(n);
    assert_eq!([synced, locked, unsynced].map(|c| caption_start(&s, c)), [f(52), f(100), f(100)]);
}

/// A locked or unsynced caption stays where it is, so it neither keeps a gap open nor makes one.
#[test]
fn captions_that_stay_put_do_not_shape_the_gaps_close_gap_closes() {
    for setting in [json!({"locked": true}), json!({"syncLock": false})] {
        let mut s = Session::default();
        let [_, (picture, _)] = two_clips(&mut s, [0, 96]);
        let caption = caption_at(&mut s, 60);
        let mut params = setting.clone();
        params["track"] = json!(s.active_sequence().unwrap().find_caption(caption).unwrap().0.0);
        s.execute("captions.setTrack", params).unwrap();
        s.execute("sequence.closeGap", json!({})).unwrap();
        let f = |n: i64| s.sequence_rate().tick_of(n);
        assert_eq!((range(&s, picture).0, caption_start(&s, caption)), (f(48), f(60)), "one press closes the gap: {setting}");
        assert!(s.execute("sequence.closeGap", json!({})).is_err(), "no gap is left: {setting}");

        let mut s = Session::default();
        two_clips(&mut s, [0, 48]);
        let caption = caption_at(&mut s, 100);
        let mut params = setting.clone();
        params["track"] = json!(s.active_sequence().unwrap().find_caption(caption).unwrap().0.0);
        s.execute("captions.setTrack", params).unwrap();
        s.state.ripple_sequence_markers = true;
        for frame in [60, 110] {
            s.execute("markers.add", json!({"time": s.sequence_rate().tick_of(frame).0})).unwrap();
        }
        let before = s.project.clone();
        let undo = s.history.undo.len();
        assert!(s.execute("sequence.closeGap", json!({})).is_err(), "nothing would move: {setting}");
        assert_eq!(*s.project, *before, "markers stay: {setting}");
        assert_eq!(s.history.undo.len(), undo);
    }
}

/// A sound edge between two frames: the gap closes by whole frames, and the command reports what closed.
#[test]
fn deleting_a_between_frames_gap_reports_the_length_that_closed() {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s.execute("file.newSequence", json!({"name": "Sounds", "video": 1, "audio": 1})).unwrap();
    let rate = s.sequence_rate();
    let tone = s.project.items.values().find(|i| !i.has_video() && i.has_audio() && i.as_media().is_some()).map(|i| i.id).unwrap();
    for frame in [0, 72] {
        s.execute("timeline.place", json!({"item": tone.0, "audioTrack": "A1", "frame": frame, "duration": rate.tick_of(24).0})).unwrap();
    }
    let second = s.active_sequence().unwrap().audio_tracks[0].items[1].id;
    let half = rate.frame_duration().0 / 2;
    s.execute("timeline.trim", json!({"clip": second.0, "edge": "in", "mode": "regular", "delta": half, "linked": false})).unwrap();
    caption_at(&mut s, 100);
    s.execute("timeline.selectGap", json!({"track":"A1","frame":50})).unwrap();
    let r = s.execute("edit.clear", json!({})).unwrap();
    assert_eq!(r["closed"], json!(rate.tick_of(48).0));
}

/// Simplify Sequence makes a copy to be flattened, so there every caption moves with the material.
#[test]
fn simplify_sequence_moves_the_captions_of_every_track_with_the_closed_gaps() {
    let mut s = Session::default();
    two_clips(&mut s, [0, 96]);
    let [_, locked, unsynced] = [(); 3].map(|_| caption_at(&mut s, 100));
    let track = |s: &Session, c: ClipId| s.active_sequence().unwrap().find_caption(c).unwrap().0.0;
    let id = track(&s, locked);
    s.execute("captions.setTrack", json!({"track": id, "locked": true})).unwrap();
    let id = track(&s, unsynced);
    s.execute("captions.setTrack", json!({"track": id, "syncLock": false})).unwrap();
    s.execute("sequence.simplify", json!({"closeGaps": true})).unwrap();
    let starts: Vec<Tick> = s.active_sequence().unwrap().caption_tracks.iter().flat_map(|t| t.captions.iter().map(|c| c.start)).collect();
    assert_eq!(starts, [s.sequence_rate().tick_of(52); 3]);
}

#[test]
fn add_edit_to_all_tracks_cuts_captions_in_one_step() {
    let mut s = Session::default();
    two_clips(&mut s, [0, 96]);
    let caption = caption_at(&mut s, 100);
    let locked = caption_at(&mut s, 100);
    let id = s.active_sequence().unwrap().find_caption(locked).unwrap().0.0;
    s.execute("captions.setTrack", json!({"track": id, "locked": true})).unwrap();
    let before = s.project.clone();
    let r = s.execute("sequence.addEditAllTracks", json!({"time": s.sequence_rate().tick_of(110).0})).unwrap();
    assert_eq!(r["cuts"], json!(3), "picture, sound and the unlocked caption");
    let tracks = &s.active_sequence().unwrap().caption_tracks;
    assert_eq!(tracks.iter().map(|t| t.captions.len()).collect::<Vec<_>>(), [1, 2]);
    let f = |n: i64| s.sequence_rate().tick_of(n);
    let pieces: Vec<_> = s.active_sequence().unwrap().caption_tracks[0].captions.iter().map(|c| (c.start, c.end())).collect();
    assert_eq!(pieces, [(f(100), f(124))], "the locked track is whole");
    let pieces: Vec<_> = s.active_sequence().unwrap().caption_tracks[1].captions.iter().map(|c| (c.start, c.end())).collect();
    assert_eq!(pieces, [(f(100), f(110)), (f(110), f(124))]);
    assert_eq!(caption_start(&s, caption), f(100));
    s.undo();
    assert_eq!(*s.project, *before, "one undo step");
}

/// Closing a gap or a Ripple Delete says once how many captions went away with the time it closed: not the ones that
/// moved or were cut, nor the ones the user had selected for deletion. One undo brings them back.
#[test]
fn closing_time_says_how_many_captions_it_removed() {
    let caption = |s: &mut Session, frame: i64| {
        let added = s.execute("captions.add", json!({"frame": frame, "durationSeconds": 0.25, "text": "words"})).unwrap();
        s.execute("edit.deselectAll", json!({})).unwrap();
        s.drain_events();
        added["caption"].as_u64().unwrap()
    };
    let told = |s: &mut Session| -> Vec<usize> {
        let removed = |e| if let crate::Event::CaptionsRemoved(n) = e { Some(n) } else { None };
        s.drain_events().into_iter().filter_map(removed).collect()
    };
    let captions = |s: &Session| s.active_sequence().unwrap().caption_tracks.iter().map(|t| t.captions.len()).sum::<usize>();

    // in the gap: two go, the one on the second clip moves with it
    let mut s = Session::default();
    let clips = clips_at(&mut s, &[0, 96, 144]);
    for frame in [56, 70, 100] {
        caption(&mut s, frame);
    }
    let before = s.project.clone();
    s.execute("timeline.selectGap", json!({"track": "V1", "frame": 60})).unwrap();
    s.execute("edit.clear", json!({})).unwrap();
    assert_eq!((told(&mut s), captions(&s)), (vec![2], 1));
    s.undo();
    assert_eq!(*s.project, *before, "one undo brings them back");

    // several clips at once: one notice for all of them, without the caption that was selected too
    let chosen = caption(&mut s, 10);
    caption(&mut s, 30);
    s.state.selection = vec![clips[0].0, clips[0].1, clips[1].0, clips[1].1];
    s.state.caption_selection = vec![ClipId(chosen)];
    s.execute("edit.rippleDelete", json!({})).unwrap();
    assert_eq!(told(&mut s), [2], "the ones on the deleted clips, not the selected one or those in the gap");

    // nothing went away: nothing is said
    s.undo();
    s.execute("edit.rippleDelete", json!({"clips": [clips[2].0.0]})).unwrap();
    assert_eq!(told(&mut s), Vec::<usize>::new());
}
