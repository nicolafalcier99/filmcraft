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
    let setup =
        TargetingSetup { video_dest: Some(video_count + 5), audio_dest: None, video_targeted: vec![0, video_count + 5], audio_targeted: vec![usize::MAX] };
    assert!(s.apply_targeting_setup(&setup));
    let tg = s.targeting();
    assert_eq!(tg.video_dest, Some(first_video), "a patch to a missing track goes to the first one");
    assert_eq!(tg.audio_dest, None, "an unpatched source stays unpatched");
    assert_eq!(tg.targeted, vec![first_video], "places with no track are left out");
}
