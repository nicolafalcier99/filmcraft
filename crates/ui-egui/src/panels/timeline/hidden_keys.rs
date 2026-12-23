//! The keyframes a picture clip's trim hides, which its corners count. An audio clip's corners count the keys of its
//! Volume line instead ([`crate::panels::timeline_volume`]).

use std::cmp::Ordering;

use filmcraft_project::TrackItem;
use filmcraft_project::graphic::is_layer;
use filmcraft_project::graphic_design::GraphicMeta;
use filmcraft_project::mask::MASK_PARAMS;
use filmcraft_render::graphic_clip::graphic_time;
use filmcraft_time::Tick;

use crate::panels::timeline_volume::placed;

/// How many of the keyframes Effect Controls shows as diamonds on `it` play before the clip's start and past its end.
/// The layers of a graphic with Responsive Design – Time move with its ends: while the clip is longer than intro and
/// outro together theirs count only outside the designed range, on a shorter one also where neither plays.
pub(super) fn of(it: &TrackItem) -> (u32, u32) {
    let (mut before, mut after) = (0u32, 0u32);
    let designed = it.graphic.as_deref().filter(|meta| meta.has_responsive_time());
    // the clip's length in media time, as the renderer reads it
    let (_, _, long) = graphic_time(it, it.source_in);
    let mut count = |side: Ordering| match side {
        Ordering::Less => before = before.saturating_add(1),
        Ordering::Greater => after = after.saturating_add(1),
        Ordering::Equal => {}
    };
    for effect in &it.effects {
        // an effect this build does not know has no rows in Effect Controls
        let Some(def) = effect.def() else { continue };
        let designed = designed.filter(|_| is_layer(effect));
        let own = def.params.iter().filter_map(|pd| effect.params.get(pd.id));
        let masks = effect.masks.iter().flat_map(|mask| MASK_PARAMS.iter().filter_map(|id| mask.param(id)));
        // one diamond for each time: X and Y with their own keyframes share the Position row's
        for param in own.chain(masks).filter(|param| param.is_animated()) {
            for media in param.key_times() {
                // the same edge rule as the Volume line's, but for a responsive layer
                count(match designed {
                    Some(meta) => outside(media, meta, long, it.reverse),
                    None => placed(it, media).1,
                });
            }
        }
    }
    (before, after)
}

/// Where a layer's key at media time `m` stands against the range `meta` designed, which Responsive Design – Time plays
/// between the ends of a clip `long` in media time: a reversed clip plays it backwards. While the clip is longer than
/// intro and outro together all of the range plays. On a shorter one only the intro's head and the outro's tail do, and
/// a key between them is past the end, or before the start when only the outro plays. A few rounding ticks past an end
/// are on it.
fn outside(m: Tick, meta: &GraphicMeta, long: Tick, reverse: bool) -> Ordering {
    const SLACK: i64 = 4;
    let from = meta.design_in.0;
    let end = from.saturating_add(meta.design_duration.0);
    let (intro, outro) = (meta.intro.0.max(0), meta.outro.0.max(0));
    // how much of the range's head and tail play, when that is not all of it
    let parts = (long.0 <= intro.saturating_add(outro)).then(|| (long.0.min(intro), long.0.saturating_sub(intro).max(0)));
    let skipped = parts.is_some_and(|(head, tail)| {
        let in_head = head > 0 && m.0 <= from.saturating_add(head).saturating_add(SLACK);
        let in_tail = tail > 0 && m.0 >= end.saturating_sub(tail).saturating_sub(SLACK);
        !in_head && !in_tail
    });
    let side = if m.0 < from.saturating_sub(SLACK) {
        Ordering::Less
    } else if m.0 > end.saturating_add(SLACK) {
        Ordering::Greater
    } else if !skipped {
        Ordering::Equal
    } else if intro > 0 {
        Ordering::Greater
    } else {
        Ordering::Less
    };
    if reverse { side.reverse() } else { side }
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_project::{ParamValue, TrackKind};

    /// The demo's first picture clip, trimmed out of the middle of longer media.
    fn clip() -> TrackItem {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).expect("demo project");
        let seq = session.active_sequence().expect("sequence");
        let track = seq.all_tracks().find(|t| t.kind == TrackKind::Video && !t.items.is_empty()).expect("picture track");
        let mut it = track.items[0].clone();
        it.source_in = Tick::from_seconds_f64(100.0);
        it.duration = Tick(4_000_000);
        it
    }

    /// Puts keys of `effect`'s `param` where the clip as it is now plays them: at `at` ticks from its start.
    fn keys(it: &mut TrackItem, effect: &str, param: &str, value: ParamValue, at: &[i64]) {
        let out = it.source_out().0 - 1;
        let (source_in, speed, reverse) = (it.source_in.0, it.speed, it.reverse);
        let param = it.effect_mut(effect).and_then(|e| e.param_mut(param)).expect("parameter");
        for &t in at {
            let rel = (t as f64 * speed) as i64;
            param.put_keyframe(Tick(if reverse { out - rel } else { source_in + rel }), value.clone());
        }
    }

    /// Position and Opacity keys each count once at the end of the clip they are trimmed past: the first and the last
    /// moment of the clip are on it, as they are for the Volume line, and a reversed or re-timed clip counts by where
    /// its keys play, not by their media times.
    #[test]
    fn picture_keys_are_counted_past_the_end_of_the_clip_they_play_past() {
        for (speed, reverse) in [(1.0, false), (2.0, false), (0.5, false), (1.0, true), (2.0, true)] {
            let mut it = clip();
            (it.speed, it.reverse) = (speed, reverse);
            assert_eq!(of(&it), (0, 0), "no keyframes");
            let end = it.duration.0;
            let point = ParamValue::Vec2(filmcraft_geom::Vec2::new(10.0, 20.0));
            keys(&mut it, "motion", "position", point, &[-400, 0, 2_000, end, end + 200]);
            keys(&mut it, "opacity", "opacity", ParamValue::Float(50.0), &[-200, -100, 1_000, end + 400, end + 600]);
            assert_eq!(of(&it), (3, 3), "speed {speed}, reverse {reverse}");
        }
    }

    /// X and Y given their own keyframes count once for each time that has one, as the Position row draws them; a mask's
    /// keyframes count too.
    #[test]
    fn separated_coordinates_and_mask_keyframes_count() {
        let mut it = clip();
        let end = it.duration.0;
        let point = ParamValue::Vec2(filmcraft_geom::Vec2::new(10.0, 20.0));
        keys(&mut it, "motion", "position", point, &[end + 200, end + 400]);
        assert!(it.effect_mut("motion").and_then(|e| e.param_mut("position")).expect("position").separate());
        assert_eq!(of(&it), (0, 2), "X and Y keyed together");
        let mask = filmcraft_project::mask::Mask::new("Mask 1", filmcraft_project::mask::MaskPath::rect(0.0, 0.0, 10.0, 10.0));
        let opacity = it.effect_mut("opacity").expect("opacity");
        opacity.masks.push(mask);
        let feather = opacity.masks[0].param_mut("feather").expect("feather");
        feather.put_keyframe(Tick(0), ParamValue::Float(3.0));
        assert_eq!(of(&it), (1, 2), "a mask's keyframe before the start");
    }

    /// A key a rounding tick past an end is on the clip, as on its Volume line.
    #[test]
    fn a_picture_key_a_rounding_tick_past_an_end_is_on_the_clip() {
        const FRAME: i64 = 8_467_200_000;
        let keyed = |mut it: TrackItem, media: Tick| {
            let opacity = it.effect_mut("opacity").and_then(|e| e.param_mut("opacity")).expect("opacity");
            opacity.put_keyframe(media, ParamValue::Float(50.0));
            of(&it)
        };
        let stretched = || {
            let mut it = clip();
            (it.speed, it.duration) = (100.0 / 137.0, Tick(137 * FRAME));
            it
        };
        for cut in 1..137 {
            let mut it = stretched();
            let media = it.moving_source_time_at(it.start + Tick(cut * FRAME));
            it.duration = Tick(cut * FRAME);
            assert_eq!(keyed(it, media), (0, 0), "cut at frame {cut}");
        }
        let mut it = stretched();
        let media = it.moving_source_time_at(it.start);
        it.source_in += Tick(1);
        assert_eq!(keyed(it, media), (0, 0), "the In edge is a tick later than it was");
        let mut it = clip();
        (it.reverse, it.duration) = (true, Tick(40 * FRAME));
        let media = it.source_in + Tick(40 * FRAME);
        assert_eq!(keyed(it, media), (0, 0), "set running forward, then reversed and trimmed to it");
    }

    /// On a graphic with Responsive Design – Time the layers' keyframes move with the trimmed clip's ends. While the
    /// clip is longer than intro and outro together those of the designed range all play, and only those outside it are
    /// counted; on a shorter one those between the parts that play are counted too. The clip's own effects stay where
    /// their media times are.
    #[test]
    fn layer_keyframes_of_a_responsive_graphic_count_by_the_designed_range() {
        let sec = Tick::from_seconds_f64;
        let graphic = |intro: f64, outro: f64| {
            let mut it = clip();
            (it.source_in, it.duration) = (Tick::ZERO, sec(3.0));
            let size = filmcraft_geom::Vec2::new(100.0, 100.0);
            it.effects.push(filmcraft_project::graphic::new_shape_layer(0, size, size, vec![]));
            let meta = GraphicMeta { intro: sec(intro), outro: sec(outro), design_duration: sec(5.0), ..Default::default() };
            it.graphic = Some(Box::new(meta));
            it
        };
        let keyed = |it: &mut TrackItem, effect: &str, at: &[f64]| {
            let opacity = it.effect_mut(effect).and_then(|e| e.param_mut("opacity")).expect("opacity");
            at.iter().for_each(|&t| {
                opacity.put_keyframe(sec(t), ParamValue::Float(50.0));
            });
        };
        let layer = filmcraft_project::graphic::SHAPE_LAYER;

        let mut it = graphic(0.0, 1.0);
        keyed(&mut it, layer, &[4.0, 5.0]);
        assert_eq!(of(&it), (0, 0), "the outro moves with the end");
        keyed(&mut it, "opacity", &[4.0, 5.0]);
        assert_eq!(of(&it), (0, 2), "the clip's own keyframes do not");
        keyed(&mut it, layer, &[-1.0, 6.0]);
        assert_eq!(of(&it), (1, 3), "outside the designed range");

        // an In trim: the intro moves with the start
        let mut it = graphic(1.0, 0.0);
        it.source_in = sec(2.0);
        keyed(&mut it, layer, &[0.0, 1.0]);
        assert_eq!(of(&it), (0, 0), "the intro moves with the start");
        keyed(&mut it, layer, &[-1.0, 6.0]);
        assert_eq!(of(&it), (1, 1), "outside the designed range");
        it.reverse = true;
        keyed(&mut it, layer, &[7.0]);
        assert_eq!(of(&it), (2, 1), "reversed, what is past the designed end stands before the start");

        // no longer than intro and outro together: only the intro's head and the outro's tail play
        let cases: [(f64, f64, f64, &[f64], (u32, u32)); 4] = [
            (2.0, 0.0, 1.0, &[0.5, 1.0, 1.5, 4.0, 5.0], (0, 3)),
            (0.0, 2.0, 1.0, &[0.0, 0.5, 3.5, 4.0, 4.5], (3, 0)),
            (1.0, 1.0, 1.5, &[0.5, 1.5, 4.0, 4.7], (0, 2)),
            (1.0, 1.0, 2.0, &[1.0, 2.0, 3.0, 4.0], (0, 2)),
        ];
        for (intro, outro, long, at, hidden) in cases {
            for (speed, reverse) in [(1.0, false), (2.0, false), (1.0, true)] {
                let mut it = graphic(intro, outro);
                (it.speed, it.reverse, it.duration) = (speed, reverse, sec(long / speed));
                keyed(&mut it, layer, at);
                let want = if reverse { (hidden.1, hidden.0) } else { hidden };
                assert_eq!(of(&it), want, "intro {intro}, outro {outro}, clip {long}, speed {speed}, reverse {reverse}");
            }
        }

        // without an intro or outro the layers are read like the clip's own effects
        let mut it = graphic(0.0, 0.0);
        keyed(&mut it, layer, &[4.0, 5.0]);
        assert_eq!(of(&it), (0, 2), "no Responsive Design");
    }
}
