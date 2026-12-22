//! Motion path: the route a selected clip's Motion > Position takes from its first keyframe to its
//! last, painted on the Program picture under the canvas controls (Premiere shows the same line).
//! Keyframes are squares with an arrow on each leg for the direction of travel, and the position
//! at the playhead is a dot.
//!
//! Interpolation eases every component of a position with the same factor, so without slopes each leg is a straight
//! line between its two keyframe values whatever the interpolation (it changes the speed along the
//! leg, not the route): the keyframe values joined up, no sampling. A steep limb can carry the clip past a keyframe
//! and back, so a leg with slopes is sampled.
//!
//! The other exception is a Hold leg: the value stays at the first keyframe and jumps at the second,
//! so nothing travels. It is drawn faint and thin with no arrow, to show where the jump goes.
//!
//! Where X and Y have their own keyframes the route is no longer straight between them: each leg is sampled.
//!
//! Display only: the keyframe squares are registered for automation
//! (`program.motionPath.<clip>.keyframe.<media ticks>`) but cannot be dragged. Edit Position keyframes in Effect
//! Controls.

use craft::behavior::{CanvasView, kurbo::Point};
use craft::ui::primitives::{ContentPainterCx, StrokeWidth};
use egui::{Pos2, Rect, Stroke, StrokeKind, Vec2, vec2};
use filmcraft_project::{Interpolation, Param};
use filmcraft_time::Tick;

use crate::FilmcraftApp;

/// Keyframes past this many are ignored, so a hostile project cannot make the overlay allocate.
const MAX_KEYFRAMES: usize = 512;
/// Legs longer than this many screen points are drawn as one solid line: a dotted line makes a
/// segment per few points, so a huge Position value would build millions of them.
const MAX_DOTTED_LEN: f32 = 20_000.0;
/// The dotted line's pattern, in screen points: a dot this long every `DOT_SPACING`. With
/// `MAX_DOTTED_LEN` it bounds the segments of one leg.
const DOT_LEN: f32 = 1.2;
const DOT_SPACING: f32 = 5.0;
/// The shortest leg, in screen points, that gets a direction arrow.
const ARROW_MIN_LEG: f32 = 24.0;
/// The straight pieces a leg is drawn with where a limb has a slope, or X and Y have their own curves.
const LEG_STEPS: i64 = 24;
/// How opaque a Hold leg is.
const HOLD_FADE: f32 = 0.35;
/// How far past the picture the path still shows, in screen points: a keyframe at the frame's edge
/// keeps its whole square.
const PICTURE_MARGIN: f32 = 8.0;

/// One selected clip's path, in sequence pixels: each keyframe's point and media time, and the legs between them.
struct ClipPath {
    clip: u64,
    points: Vec<(Point, i64)>,
    legs: Vec<Leg>,
    now: Point,
    reverse: bool,
}

/// The way from one keyframe to the next.
#[derive(Clone, Debug, PartialEq)]
struct Leg {
    /// The points the clip travels through: the two ends of a straight leg, none where it only jumps.
    route: Vec<Point>,
    /// The jump at the end of the leg, from and to.
    jump: Option<(Point, Point)>,
}

/// The keyframes of a Position, as points with their media times, and the legs between them.
fn route(param: &Param) -> (Vec<(Point, i64)>, Vec<Leg>) {
    let finite = |v: filmcraft_geom::Vec2| (v.x.is_finite() && v.y.is_finite()).then_some(Point::new(v.x, v.y));
    let at = |t: Tick| param.value_at(t).as_vec2().and_then(finite);
    let leg = |(a, b): (&(Point, i64), &(Point, i64))| {
        // up to the last moment before the next keyframe: what is left to it from there is a jump
        let last = b.1.saturating_sub(a.1).saturating_sub(1).max(0);
        let steps = (0..=LEG_STEPS).filter_map(|i| at(Tick(a.1.saturating_add((last as f64 * i as f64 / LEG_STEPS as f64) as i64))));
        let mut route: Vec<Point> = steps.collect();
        let end = route.last().copied().unwrap_or(a.0);
        let jump = (end.distance(b.0) > 0.5).then_some((end, b.0));
        if route.iter().all(|p| p.distance(a.0) < 0.01) {
            route.clear();
        }
        Leg { route, jump }
    };
    if !param.is_separated() {
        let keys: Vec<_> = param.keyframes.iter().take(MAX_KEYFRAMES).filter_map(|k| Some(((finite(k.value.as_vec2()?)?, k.time.0), k))).collect();
        let legs = keys.iter().zip(keys.iter().skip(1)).map(|((a, from), (b, to))| match from.interp {
            Interpolation::Hold => Leg { route: Vec::new(), jump: Some((a.0, b.0)) },
            _ if from.out_slope.is_none() && to.in_slope.is_none() => Leg { route: vec![a.0, b.0], jump: None },
            _ => leg((a, b)),
        });
        let legs = legs.collect();
        return (keys.into_iter().map(|(at, _)| at).collect(), legs);
    }
    let keys: Vec<(Point, i64)> = param.key_times().into_iter().take(MAX_KEYFRAMES).filter_map(|t| Some((at(t)?, t.0))).collect();
    let legs = keys.iter().zip(keys.iter().skip(1)).map(leg).collect();
    (keys, legs)
}

/// The Position paths of the selected clips under the playhead, in sequence pixels.
pub(crate) struct MotionPath {
    clips: Vec<ClipPath>,
    frame: (u32, u32),
    /// The sequence's pixel aspect: the Program canvas's document is in square units, `par` times as wide.
    par: f64,
}

/// The paths of the selected clips under the playhead whose Motion Position has keyframes; `None`
/// when there are none.
pub(crate) fn path(app: &FilmcraftApp) -> Option<MotionPath> {
    let seq = app.session.active_sequence()?;
    let ph = app.session.playhead();
    let mut clips = Vec::new();
    for clip in &app.session.state.selection {
        let Some((_, it)) = seq.find_item(*clip) else { continue };
        if ph < it.start || ph >= it.end() {
            continue;
        }
        let Some(motion) = it.effect("motion").filter(|m| m.enabled) else { continue };
        let Some(param) = motion.param("position").filter(|p| p.key_times().len() >= 2) else { continue };
        let (points, legs) = route(param);
        let now = motion.vec2_at("position", it.effect_time_at(ph));
        clips.push(ClipPath { clip: clip.0, points, legs, now: Point::new(now.x, now.y), reverse: it.reverse });
    }
    let par = crate::panels::monitor_view::pixel_aspect(app, crate::panels::monitor::Which::Program);
    let par = if par.is_finite() && par > 0.0 { par } else { 1.0 };
    (!clips.is_empty()).then_some(MotionPath { clips, frame: (seq.settings.width, seq.settings.height), par })
}

/// The dots of the leg `a`→`b` on screen, as short segments; one solid segment when the leg is too
/// long (or its length is not a number) to dot, and none when an end is not a number.
pub(crate) fn leg_segments(a: Pos2, b: Pos2) -> Vec<(Pos2, Pos2)> {
    if !a.is_finite() || !b.is_finite() {
        return Vec::new();
    }
    let len = (b - a).length();
    if !len.is_finite() || len > MAX_DOTTED_LEN {
        return vec![(a, b)];
    }
    if len <= 0.0 {
        return Vec::new();
    }
    let dir = (b - a) / len;
    let mut segments = Vec::new();
    let mut at = 0.0;
    while at < len {
        segments.push((a + dir * at, a + dir * (at + DOT_LEN).min(len)));
        at += DOT_SPACING;
    }
    segments
}

/// The dots along the points of a leg, evenly spaced over its bends.
fn route_segments(route: &[Pos2]) -> Vec<(Pos2, Pos2)> {
    if let [a, b] = route {
        return leg_segments(*a, *b);
    }
    let long: f32 = route.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    if !long.is_finite() || long > MAX_DOTTED_LEN {
        return route.windows(2).filter(|w| w.iter().all(|p| p.is_finite())).map(|w| (w[0], w[1])).collect();
    }
    let (mut segments, mut skip) = (Vec::new(), 0.0);
    for w in route.windows(2) {
        let len = (w[1] - w[0]).length();
        let dir = (w[1] - w[0]).normalized();
        let mut at = skip;
        while at < len {
            segments.push((w[0] + dir * at, w[0] + dir * (at + DOT_LEN).min(len)));
            at += DOT_SPACING;
        }
        skip = at - len;
    }
    segments
}

/// Unit direction of travel along the leg `a`→`b`, or `None` when the leg is too short for an arrow.
/// A reversed clip evaluates its effects backwards in media time, so it travels `b`→`a`.
fn travel_dir(a: Pos2, b: Pos2, reverse: bool) -> Option<Vec2> {
    let d = if reverse { a - b } else { b - a };
    let len = d.length();
    (len.is_finite() && len >= ARROW_MIN_LEG).then(|| d / len)
}

impl MotionPath {
    /// The screen point of sequence pixel `p`: through the pixel aspect into the canvas's square units, then `view`.
    fn to_screen(&self, view: &CanvasView, p: Point) -> Pos2 {
        view.to_screen(Point::new(p.x * self.par, p.y))
    }

    /// Paints the paths through `view`, inside the picture's paint and so under the canvas
    /// controls. Returns each keyframe square's screen rect and automation id.
    pub(crate) fn paint(&self, cx: &ContentPainterCx<'_>, view: &CanvasView) -> Vec<(Rect, String)> {
        let (w, h) = (f64::from(self.frame.0), f64::from(self.frame.1));
        let corners = [Point::new(0.0, 0.0), Point::new(w, 0.0), Point::new(w, h), Point::new(0.0, h)].map(|p| self.to_screen(view, p));
        if self.frame.0 == 0 || self.frame.1 == 0 || !corners.iter().all(|p| p.is_finite()) {
            return Vec::new();
        }
        let mut keys = Vec::new();
        cx.clipped(Rect::from_points(&corners).expand(PICTURE_MARGIN), |cx| keys = self.paint_clipped(cx, view));
        keys
    }

    fn paint_clipped(&self, cx: &ContentPainterCx<'_>, view: &CanvasView) -> Vec<(Rect, String)> {
        let style = cx.style_cx();
        let overlay = &style.tokens.color.overlay;
        let (line, fill) = (style.color(overlay.line).egui(), style.color(overlay.handle_fill).egui());
        let side = style.tokens.size.handle.sm;
        let mut keys = Vec::new();
        let (leg, mark) = (Stroke::new(cx.stroke_width(StrokeWidth::Medium), line), Stroke::new(cx.stroke_width(StrokeWidth::Thin), line));
        for clip in &self.clips {
            for way in &clip.legs {
                if let Some((from, to)) = way.jump {
                    // nothing travels here: the value jumps at the next keyframe
                    cx.faded(HOLD_FADE, |cx| {
                        for (from, to) in leg_segments(self.to_screen(view, from), self.to_screen(view, to)) {
                            cx.painter.line_segment([from, to], mark);
                        }
                    });
                }
                let route: Vec<Pos2> = way.route.iter().map(|p| self.to_screen(view, *p)).collect();
                for (from, to) in route_segments(&route) {
                    cx.painter.line_segment([from, to], leg);
                }
                // a chevron one small handle across at the middle of the leg, pointing along it
                let Some((a, b)) = route.first().zip(route.last()) else { continue };
                let middle = route.len() / 2;
                let around = route.get(middle.saturating_sub(1)).zip(route.get(middle)).filter(|_| route.len() > 2);
                let (before, after) = around.unwrap_or((a, b));
                let long: f32 = route.windows(2).map(|w| (w[1] - w[0]).length()).sum();
                let far = *before + (*after - *before).normalized() * long;
                if let Some(n) = travel_dir(*before, far, clip.reverse) {
                    let (mid, half) = (before.lerp(*after, 0.5), side / 2.0);
                    let across = vec2(-n.y, n.x) * half;
                    cx.painter.line_segment([mid - n * half + across, mid + n * half], leg);
                    cx.painter.line_segment([mid - n * half - across, mid + n * half], leg);
                }
            }
            for (p, time) in clip.points.iter().map(|(p, time)| (self.to_screen(view, *p), *time)).filter(|(p, _)| p.is_finite()) {
                let square = Rect::from_center_size(p, vec2(side, side));
                cx.painter.rect_filled(square, 0.0, fill);
                cx.painter.rect_stroke(square, 0.0, leg, StrokeKind::Middle);
                keys.push((square, format!("program.motionPath.{}.keyframe.{time}", clip.clip)));
            }
            let now = self.to_screen(view, clip.now);
            if now.is_finite() {
                cx.painter.circle_filled(now, side / 2.0, line);
                cx.painter.circle_stroke(now, side / 2.0, Stroke::new(cx.stroke_width(StrokeWidth::Thin), fill));
            }
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn arrows_follow_playback_direction_and_flip_for_reversed_clips() {
        let (a, b) = (pos2(0.0, 0.0), pos2(100.0, 0.0));
        assert_eq!(travel_dir(a, b, false), Some(vec2(1.0, 0.0)));
        assert_eq!(travel_dir(a, b, true), Some(vec2(-1.0, 0.0)));
        assert_eq!(travel_dir(a, pos2(10.0, 0.0), true), None);
    }

    #[test]
    fn hostile_numbers_draw_nothing_instead_of_panicking() {
        assert!(leg_segments(pos2(f32::NAN, 0.0), Pos2::ZERO).is_empty());
        assert!(leg_segments(Pos2::ZERO, pos2(f32::INFINITY, 0.0)).is_empty());
    }

    #[test]
    fn a_huge_position_does_not_build_millions_of_shapes() {
        assert!(leg_segments(Pos2::ZERO, pos2(1e9, 1e9)).len() <= 1);
        assert!(leg_segments(Pos2::ZERO, pos2(MAX_DOTTED_LEN, 0.0)).len() as f32 <= MAX_DOTTED_LEN / DOT_SPACING + 1.0);
    }

    /// A steep limb carries the clip past the next keyframe and back: the leg shows it. A leg without slopes is one line,
    /// also when it is eased.
    #[test]
    fn a_leg_that_overshoots_is_drawn_as_far_as_the_picture_goes() {
        use filmcraft_project::{HandleSide, ParamValue};
        let at = |x: f64| ParamValue::Vec2(filmcraft_geom::Vec2::new(x, x / 2.0));
        let mut p = Param::new(at(0.0));
        for (i, x) in [0.0, 100.0, 200.0].into_iter().enumerate() {
            p.put_keyframe(Tick::from_seconds_f64(i as f64), at(x));
        }
        p.keyframes[1].interp = Interpolation::EaseOut;
        assert!(route(&p).1.iter().all(|leg| leg.route.len() == 2), "the premise: nothing to sample");
        assert!(
            p.move_handle(0, HandleSide::Out, Tick::from_seconds_f64(0.9), 900.0, Default::default()) || {
                p.set_interpolation(0, Interpolation::Bezier);
                p.move_handle(0, HandleSide::Out, Tick::from_seconds_f64(0.9), 900.0, Default::default())
            }
        );
        let (keys, legs) = route(&p);
        assert_eq!(keys.len(), 3);
        let furthest = (0..=1_000).map(|i| p.vec2_at(Tick::from_seconds_f64(f64::from(i) / 1_000.0)).x).fold(0.0, f64::max);
        assert!(furthest > 110.0, "the premise: past the keyframe at 100, to {furthest}");
        let drawn = legs[0].route.iter().map(|p| p.x).fold(0.0, f64::max);
        assert!((drawn - furthest).abs() < 5.0, "drawn to {drawn}, not {furthest}");
        assert_eq!((legs[0].jump, legs[1].route.len()), (None, 2));
    }

    /// Where X and Y have their own keyframes the path goes through every keyframe of both, on the route the picture
    /// takes; a coordinate on Hold jumps at its next keyframe.
    #[test]
    fn a_separated_position_draws_the_route_the_picture_takes() {
        use filmcraft_project::ParamValue;
        let at = |x: f64, y: f64| ParamValue::Vec2(filmcraft_geom::Vec2::new(x, y));
        let mut p = Param::new(at(0.0, 0.0));
        p.put_keyframe(Tick(0), at(0.0, 0.0));
        p.put_keyframe(Tick(10_000), at(100.0, 100.0));
        let (linked, straight) = route(&p);
        assert_eq!((linked.len(), straight.len()), (2, 1));
        assert!(p.separate());
        let (keys, legs) = route(&p);
        assert_eq!(keys, linked, "separating leaves the path");
        assert!(legs.iter().flat_map(|leg| &leg.route).all(|p| (p.x - p.y).abs() < 0.1));

        // Y waits, then goes: the route bends at Y's own keyframe
        p.lanes_mut()[1].put_keyframe(Tick(6_000), ParamValue::Float(0.0));
        let (keys, legs) = route(&p);
        assert_eq!(keys.iter().map(|k| k.1).collect::<Vec<_>>(), [0, 6_000, 10_000]);
        assert!(legs[0].route.iter().all(|p| p.y.abs() < 1e-6), "along X first");
        assert!(legs.iter().all(|leg| leg.jump.is_none()));

        // X on Hold: Y still travels, and X jumps at the end
        p.lanes_mut()[0].keyframes[0].interp = Interpolation::Hold;
        let (_, legs) = route(&p);
        assert!(legs[1].route.iter().all(|p| p.x == 0.0));
        let (from, to) = legs[1].jump.expect("X jumps");
        assert!(from.x == 0.0 && to.x == 100.0);
    }
}
