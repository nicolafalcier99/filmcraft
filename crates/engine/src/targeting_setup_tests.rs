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
