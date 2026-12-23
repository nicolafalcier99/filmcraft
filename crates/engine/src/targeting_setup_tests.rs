//! The patching and targeting a user sets is kept by the tracks' places, so it can go to another sequence or project.

use serde_json::json;

use crate::{Session, TargetingSetup};

fn demo() -> Session {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s
}

#[test]
fn a_sequence_nobody_set_up_has_no_setup_to_keep() {
    assert_eq!(demo().targeting_setup(), None);
}

#[test]
fn a_setup_goes_to_another_session_by_the_places_of_the_tracks() {
    let mut a = demo();
    a.execute("timeline.setTargeting", json!({"track": "V2", "sourcePatch": true})).unwrap();
    a.execute("timeline.setTargeting", json!({"track": "A1", "sourcePatch": false})).unwrap();
    a.execute("timeline.setTargeting", json!({"track": "A2", "targeted": false})).unwrap();
    let setup = a.targeting_setup().expect("the user set it");
    assert_eq!((setup.video_dest, setup.audio_dest), (Some(1), None));
    assert!(setup.video_targeted.contains(&1) && !setup.audio_targeted.contains(&1));

    let mut b = demo();
    assert!(b.apply_targeting_setup(&setup));
    assert_eq!(b.targeting_setup(), Some(setup), "the same places, whatever the tracks' ids");
}

#[test]
fn a_sequence_the_user_already_set_up_keeps_its_own() {
    let mut s = demo();
    s.execute("timeline.setTargeting", json!({"track": "V2", "sourcePatch": true})).unwrap();
    let own = s.targeting();
    assert!(!s.apply_targeting_setup(&TargetingSetup { video_dest: Some(0), ..Default::default() }));
    assert_eq!(s.targeting(), own);
}

#[test]
fn a_setup_naming_tracks_the_sequence_does_not_have_is_brought_into_it() {
    let mut s = demo();
    let seq = s.active_sequence().unwrap();
    let (first_video, video_count) = (seq.video_tracks[0].id, seq.video_tracks.len());
    let setup = TargetingSetup {
        video_dest: Some(video_count + 5),
        audio_dest: None,
        video_targeted: vec![0, video_count + 5],
        audio_targeted: vec![usize::MAX],
        ..Default::default()
    };
    assert!(s.apply_targeting_setup(&setup));
    let tg = s.targeting();
    assert_eq!(tg.video_dest, Some(first_video), "a patch to a missing track goes to the first one");
    assert_eq!(tg.audio_dest, None, "an unpatched source stays unpatched");
    assert_eq!(tg.targeted, vec![first_video], "places with no track are left out");
}

/// The ids of the video tracks of the active sequence.
fn video_ids(s: &Session) -> Vec<filmcraft_project::TrackId> {
    s.active_sequence().unwrap().video_tracks.iter().map(|t| t.id).collect()
}

#[test]
fn tracks_the_setup_never_knew_are_targeted() {
    let mut a = demo();
    a.execute("timeline.setTargeting", json!({"track": "V2", "targeted": false})).unwrap();
    let setup = a.targeting_setup().expect("the user set it");

    let mut b = demo();
    b.execute("file.newSequence", json!({"name": "Six", "video": 6, "audio": 3})).unwrap();
    assert!(b.apply_targeting_setup(&setup));
    let (video, targeted) = (video_ids(&b), b.targeting().targeted);
    assert!(!targeted.contains(&video[1]), "switched off stays off");
    let known = setup.video_tracks.unwrap();
    assert!(video.len() > known && video[known..].iter().all(|id| targeted.contains(id)), "places past the setup's tracks");

    // an older file has no counts: it counts up to the highest place it names
    let old = TargetingSetup { video_dest: Some(0), video_targeted: vec![0, 2], ..Default::default() };
    b.execute("file.newSequence", json!({"name": "Old", "video": 4, "audio": 1})).unwrap();
    assert!(b.apply_targeting_setup(&old));
    let (video, targeted) = (video_ids(&b), b.targeting().targeted);
    assert!(targeted.contains(&video[3]) && !targeted.contains(&video[1]));
}

#[test]
fn a_track_added_after_the_setup_was_applied_is_targeted() {
    let mut a = demo();
    a.execute("timeline.setTargeting", json!({"track": "V2", "targeted": false})).unwrap();
    let setup = a.targeting_setup().expect("the user set it");

    let mut b = demo();
    assert!(b.apply_targeting_setup(&setup));
    b.execute("sequence.addTracks", json!({"video": 1})).unwrap();
    let video = video_ids(&b);
    assert!(b.targeting().targeted.contains(video.last().unwrap()));
    assert!(!b.targeting().targeted.contains(&video[1]), "switched off stays off");
    assert_eq!(b.chosen_targeting_setup(None), None, "still only what was applied");
    b.execute("timeline.setTargeting", json!({"track": "V1", "targeted": false})).unwrap();
    assert!(b.chosen_targeting_setup(None).is_some(), "changed by the user");
}

#[test]
fn a_patch_to_a_track_an_undo_took_back_goes_to_the_first_track() {
    let mut s = demo();
    s.execute("sequence.addTracks", json!({"video": 1})).unwrap();
    let added = format!("V{}", video_ids(&s).len());
    s.execute("timeline.setTargeting", json!({"track": added, "sourcePatch": true})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.targeting().video_dest, Some(video_ids(&s)[0]));
    assert_eq!(s.targeting_setup().and_then(|setup| setup.video_dest), Some(0));
}

/// A new active sequence with three video and three audio tracks.
fn three_tracks() -> Session {
    let mut s = demo();
    s.execute("file.newSequence", json!({"name": "Three", "video": 3, "audio": 3})).unwrap();
    s
}

#[test]
fn deleting_the_patched_track_keeps_the_source_patched() {
    let mut s = three_tracks();
    s.execute("timeline.setTargeting", json!({"track": "V2", "sourcePatch": true})).unwrap();
    s.execute("timeline.setTargeting", json!({"track": "A2", "sourcePatch": true})).unwrap();
    let kept = s.chosen_targeting_setup(None).expect("the user set it");
    s.execute("sequence.deleteTrack", json!({"track": "V2"})).unwrap();
    s.execute("sequence.deleteTrack", json!({"track": "A2"})).unwrap();
    let now = s.chosen_targeting_setup(Some(&kept)).expect("the user set it");
    assert_eq!((now.video_dest, now.audio_dest), (Some(0), Some(0)));
}

#[test]
fn a_track_added_after_the_last_change_of_targeting_is_not_remembered_as_off() {
    let mut s = three_tracks();
    s.execute("timeline.setTargeting", json!({"track": "V2", "targeted": false})).unwrap();
    let kept = s.chosen_targeting_setup(None).expect("the user set it");
    s.execute("sequence.addTracks", json!({"video": 1, "audio": 0})).unwrap();
    let added = video_ids(&s)[3];
    assert!(!s.targeting().targeted.contains(&added), "the sequence itself is left as it is");
    assert_eq!(s.chosen_targeting_setup(Some(&kept)), Some(kept.clone()));
    // also with nothing kept yet, or something else kept
    let all =
        TargetingSetup { video_targeted: vec![0, 1, 2], audio_targeted: vec![0, 1, 2], video_tracks: Some(3), audio_tracks: Some(3), ..Default::default() };
    for before in [None, Some(all)] {
        let now = s.chosen_targeting_setup(before.as_ref()).expect("the user set it");
        let mut later = three_tracks();
        later.execute("file.newSequence", json!({"name": "Four", "video": 4, "audio": 3})).unwrap();
        assert!(later.apply_targeting_setup(&now));
        let (video, targeted) = (video_ids(&later), later.targeting().targeted);
        assert!(targeted.contains(&video[3]) && !targeted.contains(&video[1]));
    }

    // switched on and off by hand, it is the user's choice
    s.execute("timeline.setTargeting", json!({"track": "V4", "targeted": true})).unwrap();
    s.execute("timeline.setTargeting", json!({"track": "V4", "targeted": false})).unwrap();
    let now = s.chosen_targeting_setup(Some(&kept)).expect("the user set it");
    assert_eq!(now.video_tracks, Some(4));
    assert!(!now.video_targeted.contains(&3));
}

#[test]
fn delete_tracks_taken_back_leaves_the_targeting_as_it_was() {
    let mut a = three_tracks();
    a.execute("timeline.setTargeting", json!({"track": "V3", "sourcePatch": true})).unwrap();
    let set_up = a.chosen_targeting_setup(None).expect("the user set it");
    // the same setup, only applied to another session
    let mut b = three_tracks();
    assert!(b.apply_targeting_setup(&set_up));
    for (mut s, applied) in [(a, false), (b, true)] {
        let before = s.targeting();
        s.execute("sequence.deleteTracks", json!({"video": "V3"})).unwrap();
        assert_eq!(s.targeting().video_dest, Some(video_ids(&s)[0]), "meanwhile the patch is on the first track");
        assert_eq!(s.targeting().targeted.len(), before.targeted.len() - 1);
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(s.targeting(), before, "applied: {applied}");
        s.execute("edit.redo", json!({})).unwrap();
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(s.targeting(), before, "after redo, applied: {applied}");
        if !applied {
            assert_eq!(s.chosen_targeting_setup(Some(&set_up)), Some(set_up.clone()));
        }
    }
}

#[test]
fn a_track_added_between_others_changes_nothing_in_the_kept_setup() {
    for after in ["V1", "first"] {
        let mut s = three_tracks();
        s.execute("timeline.setTargeting", json!({"track": "V2", "targeted": false})).unwrap();
        s.execute("timeline.setTargeting", json!({"track": "V3", "sourcePatch": true})).unwrap();
        let kept = s.chosen_targeting_setup(None).expect("the user set it");
        s.execute("sequence.addTracks", json!({"video": 1, "audio": 0, "videoAfter": after})).unwrap();
        assert_eq!(s.chosen_targeting_setup(Some(&kept)), Some(kept.clone()), "added after {after}");
        let fresh = s.chosen_targeting_setup(None).expect("the user set it");
        assert_eq!((fresh.video_targeted, fresh.video_dest, fresh.video_tracks), (vec![0, 2], Some(2), Some(3)), "{after}");
    }
}

/// A switch pressed while a track is gone does not lose what was set on it.
#[test]
fn a_switch_between_a_deletion_and_its_undo_leaves_the_deleted_track_as_it_was() {
    for delete in [("sequence.deleteTrack", json!({"track": "V3"})), ("sequence.deleteTracks", json!({"video": "V3"}))] {
        for switch in ["timeline.setTargeting", "timeline.toggleTargetA3"] {
            let mut s = three_tracks();
            s.execute("timeline.setTargeting", json!({"track": "V3", "sourcePatch": true})).unwrap();
            let third = video_ids(&s)[2];
            s.execute(delete.0, delete.1.clone()).unwrap();
            // the patch shows on V1 meanwhile
            assert_eq!(s.targeting().video_dest, Some(video_ids(&s)[0]));
            let params = if switch == "timeline.setTargeting" { json!({"track": "A3", "targeted": false}) } else { json!({}) };
            s.execute(switch, params).unwrap();
            s.execute("edit.undo", json!({})).unwrap();
            let now = s.targeting();
            assert!(now.targeted.contains(&third), "{} {switch}: V3 is targeted again", delete.0);
            assert_eq!(now.video_dest, Some(third), "{} {switch}: and patched", delete.0);
        }
    }
    // a patch switched off where it shows is off
    let mut s = three_tracks();
    s.execute("timeline.setTargeting", json!({"track": "V3", "sourcePatch": true})).unwrap();
    s.execute("sequence.deleteTrack", json!({"track": "V3"})).unwrap();
    s.execute("timeline.setTargeting", json!({"track": "V1", "sourcePatch": false})).unwrap();
    assert_eq!(s.targeting().video_dest, None);
}

#[test]
fn an_added_track_is_not_remembered_as_off_after_another_switch() {
    let mut s = three_tracks();
    s.execute("timeline.setTargeting", json!({"track": "V2", "targeted": false})).unwrap();
    let kept = s.chosen_targeting_setup(None).expect("the user set it");
    s.execute("sequence.addTracks", json!({"video": 1, "audio": 0})).unwrap();
    s.execute("timeline.setTargeting", json!({"track": "A3", "targeted": false})).unwrap();
    let now = s.chosen_targeting_setup(Some(&kept)).expect("the user set it");
    assert_eq!((now.video_targeted, now.video_tracks), (kept.video_targeted, kept.video_tracks));
}

/// A patch set above tracks added since is remembered at the place it has in the sequence, with the added tracks below
/// it targeted.
#[test]
fn a_patch_above_an_added_track_is_remembered_at_its_place() {
    for (add, patch, place) in [(json!({"video": 2, "audio": 0}), "V5", 4), (json!({"video": 1, "audio": 0, "videoAfter": "V1"}), "V4", 3)] {
        let mut s = three_tracks();
        s.execute("timeline.setTargeting", json!({"track": "V2", "targeted": false})).unwrap();
        let kept = s.chosen_targeting_setup(None).expect("the user set it");
        s.execute("sequence.addTracks", add).unwrap();
        s.execute("timeline.setTargeting", json!({"track": patch, "sourcePatch": true})).unwrap();
        let now = s.chosen_targeting_setup(Some(&kept)).expect("the user set it");
        assert_eq!(now.video_dest, Some(place), "{patch}");
        let mut later = Session::default();
        later.execute("file.newSequence", json!({"name": "Five", "video": 5, "audio": 3})).unwrap();
        assert!(later.apply_targeting_setup(&now));
        let video = video_ids(&later);
        assert_eq!(later.targeting().video_dest, Some(video[place]), "{patch}");
        // the track added and never switched is targeted; the one switched off by hand stays off where it now stands
        let (added, off) = if patch == "V5" { (3, 1) } else { (1, 2) };
        let targeted = later.targeting().targeted;
        assert!(targeted.contains(&video[added]) && !targeted.contains(&video[off]), "{patch}");
    }
}
