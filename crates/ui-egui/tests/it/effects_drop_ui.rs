//! Effects dragged from the Effects panel onto the Timeline: a drop on one of the selected clips
//! applies to the whole selection and keeps it; a drop on a clip outside it applies to that clip.

use crate::support::{Drive, Launch, driver};
use filmcraft_project::ClipId;
use serde_json::json;

driver!(Driver);

impl Driver {
    /// How many times `effect` is on clip `id`.
    fn count(&mut self, id: u64, effect: &str) -> usize {
        let seq = self.app().session.active_sequence().expect("a sequence");
        seq.find_item(ClipId(id)).expect("the clip").1.effects.iter().filter(|e| e.effect == effect).count()
    }

    /// Drags the Effects panel row of `effect` onto the visible middle of clip `id` and lets go.
    fn drop_on(&mut self, effect: &str, id: u64) {
        self.frames(2);
        let row = format!("effects.item.{effect}");
        self.expect_rect(&row);
        let clip = self.expect_rect(&format!("timeline.clip.{id}"));
        let lane = self.expect_rect("timeline.tracks");
        let (left, right) = (clip[0].max(lane[0]), (clip[0] + clip[2]).min(lane[0] + lane[2]));
        assert!(left < right, "clip {id} is in view");
        let to = json!({"x": (left + right) / 2.0, "y": clip[1] + clip[3] / 2.0});
        self.ok("ui.drag", json!({"from": {"id": row}, "to": to, "steps": 8}));
        self.frames(3);
    }
}

#[test]
fn an_effect_dropped_on_a_selected_clip_lands_on_the_whole_selection() {
    let mut d = Driver::demo();
    let seq = d.exec("sequence.inspect", json!({}));
    let ids: Vec<u64> = seq["video"][0]["items"].as_array().expect("V1 clips").iter().filter_map(|c| c["clip"].as_u64()).collect();
    let [c, a, b, ..] = ids[..] else { panic!("V1 holds at least three clips: {ids:?}") };
    d.ok("ui.panel.show", json!({"panel": "Effects"}));
    d.ok("ui.set", json!({"effectsSearch": "Gaussian Blur"}));
    d.exec("timeline.select", json!({"clips": [a, b]}));
    let selected = d.app().session.state.selection.clone();
    assert!(selected.contains(&ClipId(a)) && selected.contains(&ClipId(b)));
    for id in [a, b, c] {
        assert_eq!(d.count(id, "gaussian_blur"), 0);
    }

    d.drop_on("gaussian_blur", b);
    assert_eq!(d.count(b, "gaussian_blur"), 1, "on the clip under the pointer");
    assert_eq!(d.count(a, "gaussian_blur"), d.count(b, "gaussian_blur"), "on the other selected clip too");
    assert_eq!(d.app().session.state.selection, selected, "the selection stays");

    // a clip outside the selection gets it alone and becomes the selection
    d.drop_on("gaussian_blur", c);
    assert_eq!(d.count(c, "gaussian_blur"), 1);
    assert_eq!(d.count(a, "gaussian_blur"), 1, "the earlier selection is left alone");
    assert_eq!(d.count(b, "gaussian_blur"), 1, "the earlier selection is left alone");
    let now = &d.app().session.state.selection;
    assert!(now.contains(&ClipId(c)) && !now.contains(&ClipId(a)) && !now.contains(&ClipId(b)), "{now:?}");
}

/// An effect dragged onto a clip of a locked track is refused, as a dropped transition already
/// is: no effect lands, nothing becomes selected and no undo step is added. Unlocked, the same
/// drag puts the effect on that clip.
#[test]
fn an_effect_dropped_on_a_locked_clip_changes_nothing() {
    let mut d = Driver::demo();
    let seq = d.exec("sequence.inspect", json!({}));
    let first = |track: usize| seq["video"][track]["items"].as_array().and_then(|items| items.first()).and_then(|c| c["clip"].as_u64());
    let (Some(clip), Some(other)) = (first(0), first(1)) else { panic!("V1 and V2 hold clips: {seq}") };
    d.ok("ui.panel.show", json!({"panel": "Effects"}));
    d.ok("ui.set", json!({"effectsSearch": "Gaussian Blur"}));
    d.exec("timeline.select", json!({"clips": [other]}));
    d.exec("timeline.setTrack", json!({"track": "V1", "locked": true}));
    let selected = d.app().session.state.selection.clone();
    let undo = d.app().session.history.undo.len();
    let project = d.app().session.project.clone();

    d.drop_on("gaussian_blur", clip);
    assert_eq!(d.count(clip, "gaussian_blur"), 0, "a locked clip takes no effect");
    assert!(*d.app().session.project == *project, "the drop changed the project");
    assert_eq!(d.app().session.state.selection, selected, "a refused drop selects nothing");
    assert_eq!(d.app().session.history.undo.len(), undo, "a refused drop adds no undo step");

    // unlocked, the same drag lands
    d.exec("timeline.setTrack", json!({"track": "V1", "locked": false}));
    d.drop_on("gaussian_blur", clip);
    assert_eq!(d.count(clip, "gaussian_blur"), 1, "the unlocked clip takes the effect");
}
