use super::*;

#[test]
fn linear_and_hold() {
    let mut p = Param::new(ParamValue::Float(0.0));
    p.toggle_animation(Tick(0));
    p.set_at(Tick(100), ParamValue::Float(10.0));
    assert_eq!(p.f64_at(Tick(50)), 5.0);
    assert_eq!(p.f64_at(Tick(-5)), 0.0);
    assert_eq!(p.f64_at(Tick(500)), 10.0);
    p.keyframes[0].interp = Interpolation::Hold;
    assert_eq!(p.f64_at(Tick(99)), 0.0);
}

#[test]
fn set_at_before_first_keyframe_uses_default_interp() {
    let mut p = Param::new(ParamValue::Float(0.0));
    p.toggle_animation(Tick(100));
    p.keyframes[0].interp = Interpolation::Hold;
    p.set_at(Tick(0), ParamValue::Float(5.0));
    assert_eq!(p.keyframes[0].interp, Interpolation::Linear);
    assert_eq!(p.keyframes[1].interp, Interpolation::Hold);
    p.set_at(Tick(200), ParamValue::Float(7.0));
    assert_eq!(p.keyframes[2].interp, Interpolation::Hold);
}

#[test]
fn bezier_eases() {
    let mut p = Param::new(ParamValue::Vec2(Vec2::new(0.0, 0.0)));
    p.toggle_animation(Tick(0));
    p.set_at(Tick(1000), ParamValue::Vec2(Vec2::new(100.0, 50.0)));
    p.keyframes[0].interp = Interpolation::Bezier;
    p.keyframes[1].interp = Interpolation::Bezier;
    let early = p.vec2_at(Tick(100)).x;
    let mid = p.vec2_at(Tick(500)).x;
    assert!(early < 10.0, "ease-in start should be slow: {early}");
    assert!((mid - 50.0).abs() < 1.0, "symmetric ease midpoint: {mid}");
    // monotonic
    let mut last = -1.0;
    for i in 0..=100 {
        let v = p.vec2_at(Tick(i * 10)).x;
        assert!(v >= last - 1e-9);
        last = v;
    }
}

#[test]
fn text_ref_at_borrows_without_cloning_and_holds_non_interpolating_values() {
    let p = Param::new(ParamValue::Text("abc".into()));
    assert_eq!(p.text_ref_at(Tick(0)), Some("abc"));
    let f = Param::new(ParamValue::Float(1.0));
    assert_eq!(f.text_ref_at(Tick(0)), None);
    let mut p = Param::new(ParamValue::Text("a".into()));
    p.toggle_animation(Tick(0));
    p.set_at(Tick(100), ParamValue::Text("b".into()));
    assert_eq!(p.text_ref_at(Tick(50)), Some("a"), "text does not interpolate");
    assert_eq!(p.text_ref_at(Tick(100)), Some("b"));
}

#[test]
fn toggle_off_keeps_value() {
    let mut p = Param::new(ParamValue::Float(1.0));
    p.toggle_animation(Tick(0));
    p.set_at(Tick(10), ParamValue::Float(3.0));
    p.toggle_animation(Tick(5));
    assert!(!p.is_animated());
    assert_eq!(p.value, ParamValue::Float(2.0));
}

const SECOND: i64 = filmcraft_time::TICKS_PER_SECOND;

fn seconds(s: f64) -> Tick {
    Tick((s * SECOND as f64).round() as i64)
}

fn floats(keys: &[(f64, f64)]) -> Param {
    let keys: Vec<_> = keys.iter().map(|&(t, v)| Keyframe::new(seconds(t), ParamValue::Float(v))).collect();
    Param::animated(keys[0].value.clone(), keys)
}

fn points(keys: &[(f64, f64, f64)]) -> Param {
    let keys: Vec<_> = keys.iter().map(|&(t, x, y)| Keyframe::new(seconds(t), ParamValue::Vec2(Vec2::new(x, y)))).collect();
    Param::animated(keys[0].value.clone(), keys)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * (1.0 + a.abs().max(b.abs()))
}

/// Times across the parameter's keyframes and past both ends.
fn times(p: &Param) -> impl Iterator<Item = Tick> + use<> {
    let keys = p.keyframes.iter().chain(p.axes.iter().flat_map(|a| a.iter()).flat_map(|a| &a.keyframes));
    let (lo, hi) = keys.fold((i64::MAX, i64::MIN), |(lo, hi), k| (lo.min(k.time.0), hi.max(k.time.0)));
    (-3..=203).map(move |i| Tick(lo + (hi - lo) / 200 * i))
}

/// The ease every project before slopes was drawn with, written out on its own.
fn old_value(a: &Keyframe, b: &Keyframe, t: Tick) -> f64 {
    use Interpolation::*;
    let (va, vb) = (a.value.as_f64().unwrap(), b.value.as_f64().unwrap());
    if a.interp == Hold {
        return va;
    }
    let u = (t - a.time).0 as f64 / (b.time - a.time).0 as f64;
    let out = matches!(a.interp, Bezier | AutoBezier | ContinuousBezier | EaseOut);
    let into = matches!(b.interp, Bezier | AutoBezier | ContinuousBezier | EaseIn) || matches!(a.interp, Bezier | ContinuousBezier);
    let e = if out || into {
        let (x1, y1) = if out { (a.out_influence.clamp(0.01, 1.0), 0.0) } else { (1.0 / 3.0, 1.0 / 3.0) };
        let (x2, y2) = if into { (1.0 - b.in_influence.clamp(0.01, 1.0), 1.0) } else { (2.0 / 3.0, 2.0 / 3.0) };
        cubic_bezier_y_for_x(x1, y1, x2, y2, u)
    } else {
        u
    };
    va + (vb - va) * e
}

#[test]
fn curves_without_slopes_give_the_values_they_always_gave() {
    for a in Interpolation::ALL {
        for b in Interpolation::ALL {
            for influence in [0.0, 0.2, 1.0 / 3.0, 0.9, 4.0] {
                let mut p = floats(&[(0.0, -20.0), (2.0, 130.0)]);
                (p.keyframes[0].interp, p.keyframes[1].interp) = (a, b);
                (p.keyframes[0].out_influence, p.keyframes[1].in_influence) = (influence, influence);
                for i in 1..50 {
                    let t = Tick(p.keyframes[1].time.0 / 50 * i);
                    let old = old_value(&p.keyframes[0], &p.keyframes[1], t);
                    assert_eq!((p.f64_at(t).to_bits(), p.scalar_at(t).to_bits()), (old.to_bits(), old.to_bits()), "{a:?} {b:?} {influence} {i}");
                }
            }
        }
    }
}

#[test]
fn a_parameter_without_slopes_or_axes_is_written_as_before() {
    let old = r#"{"value":{"Float":1.0},"keyframes":[{"time":0,"value":{"Float":1.0},"interp":"Bezier","out_influence":0.5,"in_influence":0.25}]}"#;
    let p: Param = serde_json::from_str(old).unwrap();
    assert_eq!(serde_json::to_string(&p).unwrap(), old);
}

#[test]
fn a_smooth_keyframe_flows_through_without_overshoot() {
    let mut p = floats(&[(0.0, 0.0), (1.0, 10.0), (3.0, 100.0), (3.5, 40.0), (5.0, 40.0)]);
    for i in 0..5 {
        p.set_interpolation(i, Interpolation::Bezier);
    }
    let slope = |i: usize, side| p.limb(i, side).unwrap().slope;
    assert!(slope(1, HandleSide::Out) > 0.0, "the move does not stop at a keyframe on the way");
    assert!(close(slope(1, HandleSide::In), slope(1, HandleSide::Out)), "the limbs are joined");
    for (i, side) in [(0, HandleSide::Out), (2, HandleSide::In), (2, HandleSide::Out), (3, HandleSide::Out), (4, HandleSide::In)] {
        assert_eq!(slope(i, side), 0.0, "an end or a peak eases flat: {i} {side:?}");
    }
    assert_eq!((p.limb(0, HandleSide::In), p.limb(4, HandleSide::Out)), (None, None), "no limb where there is no curve");
    for pair in p.keyframes.windows(2) {
        let (a, b) = (pair[0].value.as_f64().unwrap(), pair[1].value.as_f64().unwrap());
        let mut last = a;
        for i in 0..=100 {
            let v = p.f64_at(Tick(pair[0].time.0 + (pair[1].time - pair[0].time).0 / 100 * i));
            assert!((a.min(b) - 1e-9..=a.max(b) + 1e-9).contains(&v), "{v} is outside {a}..{b}");
            assert!((v - last) * (b - a) >= -1e-9, "it never turns back");
            last = v;
        }
    }
}

#[test]
fn a_smooth_point_keeps_its_speed_and_stops_where_it_turns_back() {
    let mut p = points(&[(0.0, 0.0, 0.0), (1.0, 100.0, 0.0), (2.0, 200.0, 50.0), (3.0, 0.0, 0.0)]);
    for i in 0..4 {
        p.set_interpolation(i, Interpolation::Bezier);
    }
    assert!(p.limb(1, HandleSide::Out).unwrap().slope > 0.0);
    assert_eq!(p.limb(2, HandleSide::Out).unwrap().slope, 0.0);
    let step = |s: f64| (p.vec2_at(seconds(s + 1e-4)) - p.vec2_at(seconds(s - 1e-4))).length() / 2e-4;
    assert!(step(1.0) > 20.0 && step(2.0) < 5.0, "{} {}", step(1.0), step(2.0));
}

#[test]
fn a_joined_limb_takes_the_other_one_along_and_both_stop_at_the_gap() {
    let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (5.0, 100.0)]);
    p.set_interpolation(1, Interpolation::Bezier);
    assert!(p.move_handle(1, HandleSide::Out, seconds(0.5), 30.0, HandleMode::Keep));
    let limb = |p: &Param, side| p.limb(1, side).unwrap();
    let (into, out) = (limb(&p, HandleSide::In), limb(&p, HandleSide::Out));
    assert!(close(into.slope, 30.0) && close(out.slope, 30.0));
    assert!((into.length - seconds(0.5)).0.abs() <= 2 && (out.length - seconds(0.5)).0.abs() <= 2, "{into:?} {out:?}");
    // the gap before is one second, the one after four
    p.move_handle(1, HandleSide::Out, seconds(3.0), -10.0, HandleMode::Keep);
    let (into, out) = (limb(&p, HandleSide::In), limb(&p, HandleSide::Out));
    assert!(close(into.slope, -10.0), "the angle stays");
    assert!((into.length - seconds(1.0)).0.abs() <= 2 && (out.length - seconds(3.0)).0.abs() <= 2, "{into:?} {out:?}");
    p.move_handle(1, HandleSide::Out, seconds(90.0), 0.0, HandleMode::Keep);
    assert!((limb(&p, HandleSide::Out).length - seconds(4.0)).0.abs() <= 2);
    // a very short limb beside a much longer gap
    p.move_handle(1, HandleSide::In, seconds(0.01), 5.0, HandleMode::Keep);
    assert!((limb(&p, HandleSide::Out).length - seconds(0.01)).0.abs() < SECOND / 1000);
}

#[test]
fn a_split_keyframe_stays_split_until_it_is_joined() {
    let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (2.0, 100.0)]);
    p.set_interpolation(1, Interpolation::Bezier);
    p.move_handle(1, HandleSide::Out, seconds(0.5), 10.0, HandleMode::Keep);
    p.move_handle(1, HandleSide::Out, seconds(0.4), -70.0, HandleMode::Split);
    let slopes = |p: &Param| [HandleSide::In, HandleSide::Out].map(|s| p.limb(1, s).unwrap().slope.round());
    assert_eq!(slopes(&p), [10.0, -70.0]);
    p.move_handle(1, HandleSide::In, seconds(0.4), 20.0, HandleMode::Keep);
    assert_eq!(slopes(&p), [20.0, -70.0], "a later plain drag moves one limb");
    p.move_handle(1, HandleSide::In, seconds(0.3), 25.0, HandleMode::Join);
    assert_eq!(slopes(&p), [25.0, 25.0], "the dragged limb leads");
    p.move_handle(1, HandleSide::Out, seconds(0.3), 5.0, HandleMode::Keep);
    assert_eq!(slopes(&p), [5.0, 5.0], "and they stay together");
}

#[test]
fn the_curve_leaves_its_keyframes_at_the_slope_of_the_limbs() {
    let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (2.0, 50.0)]);
    p.set_interpolation(1, Interpolation::Bezier);
    p.move_handle(1, HandleSide::Out, seconds(0.4), 80.0, HandleMode::Keep);
    let slope = |a: f64, b: f64| (p.f64_at(seconds(b)) - p.f64_at(seconds(a))) / (b - a);
    assert!((slope(1.0, 1.001) - 80.0).abs() < 1.0, "between equal values too: {}", slope(1.0, 1.001));
    assert!((slope(0.999, 1.0) - 80.0).abs() < 1.0);
    for t in times(&p) {
        assert_eq!(p.f64_at(t).to_bits(), p.scalar_at(t).to_bits(), "sound reads the same curve");
    }
}

/// Dragging a limb of a curve from an older project changes nothing at the far end of the segment.
#[test]
fn moving_a_limb_of_an_old_curve_keeps_the_far_end_as_it_was() {
    let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (2.0, 100.0)]);
    p.keyframes[1].interp = Interpolation::Bezier;
    let end = |p: &Param| (p.f64_at(seconds(2.0)) - p.f64_at(seconds(1.999))) / 0.001;
    let before = end(&p);
    p.move_handle(1, HandleSide::Out, seconds(0.3), 40.0, HandleMode::Keep);
    assert!((end(&p) - before).abs() < 1.0, "{} {before}", end(&p));
}

#[test]
fn other_kinds_of_keyframe_drop_the_slopes() {
    for interp in [Interpolation::Linear, Interpolation::Hold, Interpolation::EaseIn, Interpolation::EaseOut] {
        let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (2.0, 80.0)]);
        let mut plain = p.clone();
        p.set_interpolation(1, Interpolation::Bezier);
        p.move_handle(1, HandleSide::Out, seconds(0.9), -40.0, HandleMode::Split);
        assert_ne!(p, plain);
        p.set_interpolation(1, interp);
        plain.keyframes[1].interp = interp;
        assert_eq!(p, plain, "{interp:?}");
    }
}

#[test]
fn a_new_keyframe_after_a_smooth_one_is_linear() {
    let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (2.0, 80.0)]);
    p.set_interpolation(1, Interpolation::Bezier);
    p.set_at(seconds(1.5), ParamValue::Float(3.0));
    assert_eq!((p.keyframes[2].interp, p.keyframes[2].out_slope), (Interpolation::Linear, None));
}

#[test]
fn damaged_numbers_never_reach_the_picture() {
    let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN, 1e300];
    for a in bad {
        for b in bad {
            for mut p in [floats(&[(0.0, 0.0), (1.0, 50.0), (2.0, 50.0)]), points(&[(0.0, 0.0, 0.0), (1.0, 50.0, 2.0), (2.0, 50.0, 2.0)])] {
                for k in &mut p.keyframes {
                    k.interp = Interpolation::Bezier;
                    (k.out_slope, k.in_slope, k.out_influence, k.in_influence) = (Some(a), Some(b), b, a);
                }
                for t in times(&p) {
                    assert!(p.scalar_at(t).is_finite() && p.f64_at(t).is_finite() && p.vec2_at(t).length().is_finite(), "{a} {b}");
                }
                assert!(!p.move_handle(1, HandleSide::Out, Tick(5), a, HandleMode::Keep) || p.keyframes[1].out_slope.unwrap().is_finite());
                p.move_handle(usize::MAX, HandleSide::In, Tick(i64::MIN), a, HandleMode::Join);
                p.separate();
                for t in times(&p) {
                    assert!(p.vec2_at(t).length().is_finite(), "{a} {b}");
                }
                p.link();
            }
        }
    }
    let key = |slope: &str| format!(r#"{{"time":0,"value":{{"Float":1.0}},"interp":"Bezier","out_slope":{slope},"in_slope":null}}"#);
    assert_eq!(serde_json::from_str::<Keyframe>(&key("null")).unwrap().out_slope, None);
    assert!(serde_json::from_str::<Keyframe>(&key("1e300")).unwrap().out_slope.unwrap() < 1e20);
    assert!(serde_json::from_str::<Keyframe>(&key("1e999")).is_err(), "refused, not a crash");
}

#[test]
fn damaged_axes_are_dropped() {
    let float = r#"{"value":{"Float":1.0}}"#;
    let point = r#"{"value":{"Vec2":{"x":1.0,"y":2.0}}}"#;
    let nested = format!(r#"{{"value":{{"Float":1.0}},"axes":[{float},{float}]}}"#);
    let read = |axes: &str| serde_json::from_str::<Param>(&format!(r#"{{"value":{{"Vec2":{{"x":7.0,"y":8.0}}}},"axes":{axes}}}"#)).unwrap();
    assert!(read(&format!("[{float},{float}]")).is_separated());
    assert!(!read(&format!("[{float},{point}]")).is_separated());
    let deep = read(&format!("[{nested},{float}]"));
    assert!(deep.axes.iter().flat_map(|a| a.iter()).all(|a| !a.is_separated()));
    let mut wrong = Param::new(ParamValue::Float(3.0));
    wrong.axes = Some(Box::new([Param::new(ParamValue::Float(1.0)), Param::new(ParamValue::Float(1.0))]));
    assert_eq!(wrong.value_at(Tick(0)), ParamValue::Float(3.0), "a number has no axes");
}

fn curved_point() -> Param {
    let mut p = points(&[(0.0, 0.0, 10.0), (1.0, 100.0, 40.0), (3.0, 220.0, -50.0), (4.0, 220.0, -50.0), (5.0, 0.0, 0.0)]);
    p.set_interpolation(0, Interpolation::Bezier);
    p.set_interpolation(1, Interpolation::Bezier);
    p.set_interpolation(2, Interpolation::EaseIn);
    p.move_handle(1, HandleSide::Out, seconds(0.6), 90.0, HandleMode::Split);
    p.keyframes[3].interp = Interpolation::Hold;
    p
}

#[test]
fn separating_and_linking_keep_the_move() {
    let joined = curved_point();
    let mut p = joined.clone();
    assert!(p.separate());
    assert!(p.is_separated() && p.is_animated() && p.keyframes.is_empty());
    for t in times(&joined) {
        let (a, b) = (joined.vec2_at(t), p.vec2_at(t));
        assert!(close(a.x, b.x) && close(a.y, b.y), "{t:?} {a:?} {b:?}");
    }
    assert_eq!(serde_json::from_str::<Param>(&serde_json::to_string(&p).unwrap()).unwrap(), p, "it reads back");
    assert!(!p.separate(), "already apart");
    assert!(p.link());
    assert!(!p.is_separated());
    assert_eq!(
        p.keyframes.iter().map(|k| (k.time, k.interp, k.value.clone())).collect::<Vec<_>>(),
        joined.keyframes.iter().map(|k| (k.time, k.interp, k.value.clone())).collect::<Vec<_>>()
    );
    for t in times(&joined) {
        assert!((joined.vec2_at(t) - p.vec2_at(t)).length() < 1e-3, "{t:?}");
    }
}

/// A way that goes right and then down, smooth at the corner: along the way its limbs are one line, in X and in Y they
/// are not.
fn corner() -> Param {
    let mut p = points(&[(0.0, 0.0, 0.0), (1.0, 100.0, 0.0), (2.0, 100.0, 100.0)]);
    p.set_interpolation(1, Interpolation::Bezier);
    assert_eq!((p.keyframes[1].in_slope, p.keyframes[1].out_slope, p.keyframes[1].split), (Some(100.0), Some(100.0), false), "the premise");
    p
}

#[test]
fn a_limb_of_x_leaves_the_leg_after_a_corner_alone() {
    let mut p = corner();
    assert!(p.separate());
    let [x, _] = p.lanes_mut() else { panic!("X and Y") };
    assert!(x.move_handle(1, HandleSide::In, seconds(1.0 / 3.0), 120.0, HandleMode::Keep));
    for t in (100..=200).map(|i| seconds(f64::from(i) / 100.0)) {
        assert_eq!(x.f64_at(t), 100.0, "{t:?}");
    }
    // on a straight way the limbs of X and Y are one line, and stay one
    let mut p = points(&[(0.0, 0.0, 0.0), (1.0, 100.0, 30.0), (2.0, 200.0, 60.0)]);
    p.set_interpolation(1, Interpolation::Bezier);
    assert!(p.separate());
    for lane in p.lanes_mut() {
        assert!(!lane.keyframes[1].split);
        assert!(lane.move_handle(1, HandleSide::In, seconds(0.5), 70.0, HandleMode::Keep));
        assert_eq!((lane.keyframes[1].in_slope, lane.keyframes[1].out_slope), (Some(70.0), Some(70.0)));
    }
}

#[test]
fn a_corner_linked_again_is_joined_or_split_as_it_was() {
    let mut split = corner();
    assert!(split.move_handle(1, HandleSide::Out, None, 40.0, HandleMode::Split));
    let mut straight = points(&[(0.0, 0.0, 0.0), (1.0, 100.0, 0.0), (2.0, 200.0, 0.0)]);
    straight.set_interpolation(1, Interpolation::Bezier);
    assert!(straight.move_handle(1, HandleSide::Out, None, 100.0, HandleMode::Split));
    // up and down again while X goes straight on: only Y's limbs are bent
    let mut roof = points(&[(0.0, 0.0, 0.0), (1.0, 100.0, 50.0), (2.0, 200.0, 0.0)]);
    roof.set_interpolation(1, Interpolation::Bezier);
    assert_eq!(Axis::ALL.map(|axis| roof.axis(axis).unwrap().keyframes[1].split), [false, true]);
    for before in [corner(), split, straight, roof] {
        let mut p = before.clone();
        assert!(p.separate() && p.link());
        let shape = |p: &Param| p.keyframes.iter().map(|k| (k.time, k.value.clone(), k.interp, k.split)).collect::<Vec<_>>();
        assert_eq!(shape(&p), shape(&before));
        for (now, was) in p.keyframes.iter().zip(&before.keyframes) {
            assert_eq!((now.in_influence, now.out_influence), (was.in_influence, was.out_influence));
            for (now, was) in [(now.in_slope, was.in_slope), (now.out_slope, was.out_slope)] {
                assert!(now.zip(was).map_or(now == was, |(now, was)| close(now, was)), "{now:?} {was:?}");
            }
        }
    }
}

/// A picture made wider bends the limbs of a corner apart; made as wide as it was, they are one line again.
#[test]
fn a_wider_picture_splits_the_limbs_at_a_corner() {
    let wider = |by: f64| {
        move |v: ParamValue| match v {
            ParamValue::Vec2(v) => ParamValue::Vec2(Vec2::new(v.x * by, v.y)),
            other => other,
        }
    };
    let mut p = corner();
    p.map_values(wider(2.0));
    assert!(p.keyframes[1].split);
    let after = p.limb(1, HandleSide::Out);
    assert!(p.move_handle(1, HandleSide::In, None, 120.0, HandleMode::Keep));
    assert_eq!(p.limb(1, HandleSide::Out), after);
    let mut p = corner();
    p.map_values(wider(2.0));
    p.map_values(wider(0.5));
    assert_eq!(p, corner());
}

/// X and Y with keyframes at different times: linking keeps every place that had a keyframe.
#[test]
fn linking_apart_axes_passes_through_every_keyframe() {
    let mut p = points(&[(0.0, 0.0, 0.0), (2.0, 100.0, 100.0)]);
    p.separate();
    let axes = p.axes.as_mut().unwrap();
    axes[0].put_keyframe(seconds(0.5), ParamValue::Float(80.0));
    axes[1].put_keyframe(seconds(1.5), ParamValue::Float(-30.0));
    let apart = p.clone();
    assert!(p.link());
    assert_eq!(p.keyframes.iter().map(|k| k.time).collect::<Vec<_>>(), [0.0, 0.5, 1.5, 2.0].map(seconds));
    for t in times(&p) {
        assert!((apart.vec2_at(t) - p.vec2_at(t)).length() < 1e-3, "straight pieces stay straight");
    }
}

#[test]
fn an_axis_can_be_read_without_separating() {
    let p = curved_point();
    let (x, y) = (p.axis(Axis::X).unwrap(), p.axis(Axis::Y).unwrap());
    for t in times(&p) {
        assert!(close(x.f64_at(t), p.vec2_at(t).x) && close(y.f64_at(t), p.vec2_at(t).y));
    }
    assert!(floats(&[(0.0, 1.0)]).axis(Axis::X).is_none());
}

#[test]
fn a_separated_point_takes_the_edits_of_a_point() {
    let mut p = points(&[(0.0, 0.0, 0.0), (2.0, 100.0, 40.0)]);
    p.separate();
    let count = |p: &Param| p.axes.as_ref().map(|a| [a[0].keyframes.len(), a[1].keyframes.len()]);
    p.set_at(seconds(1.0), ParamValue::Vec2(Vec2::new(90.0, 20.0)));
    assert_eq!(count(&p), Some([3, 2]), "only the coordinate that changed gets a keyframe");
    assert_eq!(p.vec2_at(seconds(1.0)), Vec2::new(90.0, 20.0));
    p.put_keyframe(seconds(1.5), ParamValue::Vec2(Vec2::new(1.0, 2.0)));
    assert_eq!(count(&p), Some([4, 3]));
    assert_eq!((p.next_keyframe(seconds(0.0)), p.prev_keyframe(seconds(1.5))), (Some(seconds(1.0)), Some(seconds(1.0))));
    assert!(p.remove_keyframe_at(seconds(1.0)) && !p.remove_keyframe_at(seconds(1.0)));
    assert_eq!(count(&p), Some([3, 3]));
    let mut off = p.clone();
    off.toggle_animation(seconds(1.5));
    assert_eq!((off.is_separated(), off.is_animated(), off.vec2_at(Tick(0))), (false, false, Vec2::new(1.0, 2.0)));
    for t in [0.0, 1.5, 2.0] {
        p.remove_keyframe_at(seconds(t));
    }
    assert_eq!((p.is_separated(), p.is_animated(), p.vec2_at(Tick(0))), (false, false, Vec2::new(100.0, 40.0)), "a still point has one value again");
}

#[test]
fn changing_the_units_of_the_values_keeps_the_shape() {
    let scale = |v: ParamValue| match v {
        ParamValue::Vec2(v) => ParamValue::Vec2(Vec2::new(v.x * 2.0 + 5.0, v.y * 2.0 - 1.0)),
        ParamValue::Float(v) => ParamValue::Float(v * 2.0 + 5.0),
        other => other,
    };
    let mut apart = curved_point();
    apart.separate();
    for before in [curved_point(), apart] {
        let mut after = before.clone();
        after.map_values(scale);
        for t in times(&before) {
            let (a, b) = (before.vec2_at(t), after.vec2_at(t));
            assert!(close(a.x * 2.0 + 5.0, b.x) && close(a.y * 2.0 - 1.0, b.y), "{a:?} {b:?}");
        }
    }
    let mut before = floats(&[(0.0, 0.0), (1.0, 0.0), (2.0, 9.0)]);
    before.set_interpolation(1, Interpolation::Bezier);
    before.move_handle(1, HandleSide::In, seconds(0.7), 33.0, HandleMode::Keep);
    let mut after = before.clone();
    after.map_values(scale);
    for t in times(&before) {
        assert!(close(before.f64_at(t) * 2.0 + 5.0, after.f64_at(t)));
    }
}

#[test]
fn changing_the_speed_keeps_the_shape() {
    let mut p = curved_point();
    for apart in [false, true] {
        if apart {
            p.separate();
        }
        let mut fast = p.clone();
        fast.retime(2.0, |t| Tick(t.0 / 2));
        for t in times(&p) {
            assert!((p.vec2_at(t) - fast.vec2_at(Tick(t.0 / 2))).length() < 1e-3);
        }
    }
}

/// A steep limb can carry the curve past a value the parameter takes; what is drawn and heard stays inside it. A curve
/// without slopes, and a stored value outside, read as they always did.
#[test]
fn a_steep_curve_is_read_inside_the_range_of_its_parameter() {
    let mut e = crate::find_effect("opacity").unwrap().instance();
    let mut p = Param::new(ParamValue::Float(20.0));
    for (s, v) in [(0.0, 20.0), (1.0, 90.0), (2.0, 95.0)] {
        p.put_keyframe(Tick::from_seconds_f64(s), ParamValue::Float(v));
    }
    p.set_interpolation(1, Interpolation::Bezier);
    assert!(p.move_handle(1, HandleSide::Out, Tick::from_seconds_f64(0.5), 200.0, HandleMode::Split));
    let peak = |f: &dyn Fn(Tick) -> f64| (0..=100).map(|i| f(Tick::from_seconds_f64(f64::from(i) / 50.0))).fold(0.0, f64::max);
    assert!(peak(&|t| p.f64_at(t)) > 105.0, "the curve itself goes past 100");
    e.params.insert("opacity".into(), p);
    assert_eq!(peak(&|t| e.f64_at("opacity", t)), 100.0);
    e.params.insert("opacity".into(), Param::new(ParamValue::Float(130.0)));
    assert_eq!(e.f64_at("opacity", Tick::ZERO), 130.0, "a stored value is left as it is");
}

/// An end keyframe is made smooth, and later the curve goes on past it: smooth again follows the new way through it.
/// Limbs somebody shaped stay.
#[test]
fn smooth_again_follows_a_way_that_was_not_there_before() {
    let mut p = floats(&[(0.0, 0.0), (1.0, 50.0)]);
    p.set_interpolation(1, Interpolation::Bezier);
    assert_eq!(p.keyframes[1].in_slope, Some(0.0), "an end is flat");
    p.put_keyframe(seconds(2.0), ParamValue::Float(100.0));
    let untouched = p.clone();
    p.set_interpolation(1, Interpolation::Bezier);
    let slope = |p: &Param, side| p.limb(1, side).unwrap().slope;
    assert!(slope(&p, HandleSide::In) > 10.0 && close(slope(&p, HandleSide::In), slope(&p, HandleSide::Out)), "{:?}", p.keyframes[1]);
    // shaped by hand: flat but longer, flat but split, and steep
    for (length, slope, mode) in [(0.7, 0.0, HandleMode::Keep), (1.0 / 3.0, 0.0, HandleMode::Split), (0.7, 5.0, HandleMode::Keep)] {
        let mut shaped = untouched.clone();
        assert!(shaped.move_handle(1, HandleSide::Out, seconds(length), slope, mode));
        let before = shaped.clone();
        shaped.set_interpolation(1, Interpolation::Bezier);
        assert_eq!(shaped, before, "{length} {slope} {mode:?}");
    }
}

/// A keyframe has one limb with a slope: made Bezier it keeps that limb. A split one keeps the other limb as it is drawn,
/// one that is not split gets the same slope on the other side. A keyframe without a slope of its own becomes smooth.
#[test]
fn a_limb_shaped_on_one_side_stays_when_the_keyframe_becomes_bezier() {
    use Interpolation::{AutoBezier, Bezier, ContinuousBezier, EaseIn, EaseOut};
    let keyed = |interp| {
        let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (4.0, 100.0)]);
        p.keyframes[1].interp = interp;
        p
    };
    let limbs = |p: &Param| [HandleSide::In, HandleSide::Out].map(|side| p.limb(1, side));
    for kind in [Bezier, AutoBezier, ContinuousBezier] {
        for side in [HandleSide::In, HandleSide::Out] {
            let mut p = keyed(kind);
            (p.keyframes[1].in_influence, p.keyframes[1].out_influence) = (0.5, 0.004);
            assert!(p.move_handle(1, side, seconds(0.7), 30.0, HandleMode::Split));
            assert!(p.keyframes[1].in_slope.is_none() || p.keyframes[1].out_slope.is_none(), "the premise");
            let before = p.clone();
            p.set_interpolation(1, Bezier);
            assert_eq!(limbs(&p), limbs(&before), "{kind:?} {side:?}");
            assert!(p.keyframes[1].split);
            assert!(times(&p).all(|t| close(p.f64_at(t), before.f64_at(t))), "{kind:?} {side:?}: the curve is drawn as it was");
        }
    }
    for (kind, side) in [(EaseOut, HandleSide::Out), (EaseIn, HandleSide::In)] {
        let mut p = keyed(kind);
        assert!(p.move_handle(1, side, seconds(0.7), 30.0, HandleMode::Keep));
        let shaped = p.limb(1, side);
        p.set_interpolation(1, Bezier);
        assert_eq!(p.limb(1, side), shaped, "{kind:?}");
        assert!(limbs(&p).iter().all(|limb| limb.is_some_and(|limb| close(limb.slope, 30.0))), "{kind:?}: one straight line, {:?}", limbs(&p));
        assert!(!p.keyframes[1].split);
    }
    // the keyframe before had its limb moved, which left a flat one here: not this keyframe's own
    let mut p = keyed(Interpolation::Linear);
    p.keyframes[0].interp = Bezier;
    assert!(p.move_handle(0, HandleSide::Out, seconds(0.5), 10.0, HandleMode::Keep));
    assert_eq!((p.keyframes[1].in_slope, p.keyframes[1].out_slope), (Some(0.0), None), "the premise");
    // and an old one without any slope
    let mut old = keyed(Bezier);
    (old.keyframes[1].in_influence, old.keyframes[1].out_influence) = (0.8, 0.8);
    for mut p in [p, old] {
        p.set_interpolation(1, Bezier);
        assert!(limbs(&p).iter().all(|limb| limb.is_some_and(|limb| limb.slope > 10.0)), "smooth: {:?}", limbs(&p));
    }
}

/// The speed at a keyframe changes and each limb keeps its reach.
#[test]
fn a_limb_can_get_a_slope_and_keep_its_length() {
    let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (4.0, 100.0)]);
    p.set_interpolation(1, Interpolation::Bezier);
    p.move_handle(1, HandleSide::Out, seconds(2.0), 10.0, HandleMode::Keep);
    let limbs = |p: &Param| [HandleSide::In, HandleSide::Out].map(|side| p.limb(1, side).unwrap());
    let before = limbs(&p);
    assert_ne!(before[0].length, before[1].length);
    assert!(p.move_handle(1, HandleSide::Out, None, 30.0, HandleMode::Keep));
    let after = limbs(&p);
    assert_eq!(before.map(|l| l.length), after.map(|l| l.length));
    assert!(after.iter().all(|l| close(l.slope, 30.0)), "{after:?}");
    // an ease from before slopes: it is drawn as long as before
    let mut old = floats(&[(0.0, 0.0), (1.0, 50.0), (4.0, 100.0)]);
    old.keyframes[1].interp = Interpolation::Bezier;
    (old.keyframes[1].in_influence, old.keyframes[1].out_influence) = (0.0, 0.5);
    let before = limbs(&old);
    assert!(old.move_handle(1, HandleSide::Out, None, 7.0, HandleMode::Keep));
    assert_eq!(before.map(|l| l.length), limbs(&old).map(|l| l.length));
}

/// X jumps from a held keyframe while Y has flat limbs at the same times: linked, the jump stays a jump.
#[test]
fn linking_keeps_a_jump_beside_flat_limbs() {
    let mut p = points(&[(0.0, 0.0, 30.0), (1.0, 100.0, 30.0), (2.0, 100.0, 30.0)]);
    p.separate();
    let axes = p.axes.as_mut().unwrap();
    axes[0].set_interpolation(0, Interpolation::Hold);
    axes[1].set_interpolations(&[0, 1, 2], Interpolation::Bezier);
    assert!(axes[1].keyframes[0].out_slope.is_some());
    let apart = p.clone();
    assert!(p.link());
    for t in times(&apart) {
        assert_eq!(apart.vec2_at(t), p.vec2_at(t), "{t:?}");
    }
}

/// X shaped by hand and Y with a keyframe at a time X has none: one curve can't draw every piece, but each piece only
/// one coordinate moves in, each straight one and each held one is the same as before.
#[test]
fn linking_shaped_axes_keeps_what_one_curve_can_draw() {
    let mut p = points(&[(0.0, 0.0, 10.0), (2.0, 100.0, 10.0), (3.0, 200.0, 60.0), (4.0, 200.0, 60.0), (5.0, 300.0, 60.0)]);
    p.separate();
    let axes = p.axes.as_mut().unwrap();
    axes[0].set_interpolation(0, Interpolation::Bezier);
    assert!(axes[0].move_handle(0, HandleSide::Out, seconds(0.9), 90.0, HandleMode::Keep));
    axes[0].set_interpolation(3, Interpolation::Hold);
    axes[1].remove_keyframe_at(seconds(2.0));
    axes[1].put_keyframe(seconds(1.0), ParamValue::Float(10.0));
    let apart = p.clone();
    assert!(p.link());
    assert_eq!(p.keyframes.iter().map(|k| k.time).collect::<Vec<_>>(), [0.0, 1.0, 2.0, 3.0, 4.0, 5.0].map(seconds));
    for k in &p.keyframes {
        assert!((apart.vec2_at(k.time) - p.vec2_at(k.time)).length() < 1e-6, "{:?}", k.time);
    }
    let middle = apart.vec2_at(seconds(0.5));
    assert!((middle.x - (apart.vec2_at(seconds(1.0)).x) / 2.0).abs() > 1.0, "the first piece is curved");
    for (from, to, what) in [(0, 100, "only X moves"), (200, 300, "both go straight"), (300, 400, "both stand"), (400, 499, "X waits for its jump")] {
        for t in (from..=to).map(|i| seconds(f64::from(i) / 100.0)) {
            let (a, b) = (apart.vec2_at(t), p.vec2_at(t));
            assert!((a - b).length() < 1e-3, "{what}: {t:?} {a:?} {b:?}");
        }
    }
}

/// The mirrored curve has at every time the value the curve had that far from the other end: for every pair of kinds,
/// with and without slopes, and mirrored twice it is the curve it was.
#[test]
fn a_mirrored_curve_runs_backwards_through_the_same_values() {
    let check = |p: &Param, what: &str| {
        let mut back = p.clone();
        assert!(back.mirror_keyframes(seconds(0.0), seconds(5.0)));
        for i in 1..100 {
            let (t, mirrored) = (seconds(f64::from(i) * 0.05), seconds(5.0 - f64::from(i) * 0.05));
            assert!(close(p.f64_at(t), back.f64_at(mirrored)), "{what} {i}: {} {}", p.f64_at(t), back.f64_at(mirrored));
        }
        let mut again = back;
        again.mirror_keyframes(seconds(0.0), seconds(5.0));
        assert!((1..100).map(|i| seconds(f64::from(i) * 0.05)).all(|t| close(p.f64_at(t), again.f64_at(t))), "{what} twice");
    };
    let smooth = Interpolation::ALL.into_iter().filter(|k| *k != Interpolation::Hold);
    for a in smooth.clone() {
        for b in smooth.clone() {
            let mut p = floats(&[(0.0, -20.0), (2.0, 130.0), (5.0, 40.0)]);
            (p.keyframes[0].interp, p.keyframes[1].interp) = (a, b);
            (p.keyframes[0].out_influence, p.keyframes[1].in_influence, p.keyframes[1].out_influence) = (0.7, 0.2, 0.9);
            check(&p, &format!("{a:?} {b:?}"));
        }
    }
    let mut p = floats(&[(0.0, 0.0), (1.0, 50.0), (3.0, 100.0), (5.0, 20.0)]);
    p.set_interpolations(&[0, 1, 2, 3], Interpolation::Bezier);
    p.move_handle(1, HandleSide::Out, seconds(1.5), 80.0, HandleMode::Split);
    check(&p, "bent by hand");
}

#[test]
fn a_mirrored_move_goes_back_along_its_path_and_a_held_piece_stays_held() {
    let p = curved_point();
    let mut back = p.clone();
    assert!(back.mirror_keyframes(seconds(0.0), seconds(3.0)));
    for i in 1..60 {
        let (t, mirrored) = (seconds(f64::from(i) * 0.05), seconds(3.0 - f64::from(i) * 0.05));
        assert!((p.vec2_at(t) - back.vec2_at(mirrored)).length() < 1e-3, "{i}");
    }
    assert_eq!(back.keyframes[3..], p.keyframes[3..], "outside the piece nothing changes");
    let mut held = floats(&[(0.0, 0.0), (1.0, 10.0), (3.0, 20.0)]);
    held.keyframes[0].interp = Interpolation::Hold;
    held.mirror_keyframes(seconds(0.0), seconds(3.0));
    assert!(close(held.f64_at(seconds(1.0)), 15.0), "the straight piece is the first one now");
    assert!(close(held.f64_at(seconds(2.9)), 10.0) && close(held.f64_at(seconds(3.0)), 0.0), "the held one the second");
}
