//! The curve between two keyframes, and the limbs that shape it.
use super::{Interpolation, Keyframe, Param, ParamValue, curve_parameter, default_influence, ease};
use filmcraft_time::Tick;
use serde::Deserialize;

/// The steepest slope a curve is drawn with. A damaged project can hold any number.
const MAX_SLOPE: f64 = 1e12;
/// The shortest limb, as a part of the gap to the neighbour: a joined limb keeps its length beside a much longer gap.
const MIN_LIMB: f64 = 1e-6;

/// The side of a keyframe a limb stands on, in the parameter's own time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleSide {
    In,
    Out,
}

impl HandleSide {
    pub fn other(self) -> Self {
        match self {
            Self::In => Self::Out,
            Self::Out => Self::In,
        }
    }
}

/// What dragging one limb does to the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HandleMode {
    /// As the keyframe is: joined limbs move together, split ones apart.
    #[default]
    Keep,
    /// Only this limb moves, and the keyframe stays split.
    Split,
    /// Both limbs are put back in one straight line.
    Join,
}

/// A limb as it is drawn: how far it reaches from its keyframe and how steep it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb {
    pub length: Tick,
    /// Value units per second.
    pub slope: f64,
}

/// Reads a slope a damaged project may hold: too steep a one is limited.
pub(super) fn safe_slope<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.and_then(finite_slope))
}

fn finite_slope(slope: f64) -> Option<f64> {
    slope.is_finite().then(|| slope.clamp(-MAX_SLOPE, MAX_SLOPE))
}

fn influence(stored: f64) -> f64 {
    if stored.is_finite() { stored.clamp(MIN_LIMB, 1.0) } else { default_influence() }
}

fn seconds(t: Tick) -> f64 {
    t.0 as f64 / filmcraft_time::TICKS_PER_SECOND as f64
}

/// Whether this kind of keyframe eases the side.
fn eases(interp: Interpolation, side: HandleSide) -> bool {
    match interp {
        Interpolation::Bezier | Interpolation::AutoBezier | Interpolation::ContinuousBezier => true,
        Interpolation::EaseIn => side == HandleSide::In,
        Interpolation::EaseOut => side == HandleSide::Out,
        Interpolation::Linear | Interpolation::Hold => false,
    }
}

/// Whether the segment leaving `a` eases into the next keyframe whatever that one is: a Bezier keyframe without slopes.
fn eases_the_next(a: &Keyframe) -> bool {
    a.out_slope.is_none() && matches!(a.interp, Interpolation::Bezier | Interpolation::ContinuousBezier)
}

/// Whether the limbs are as an end or a peak that becomes smooth gets them: joined, flat, of the default length.
fn untouched(k: &Keyframe) -> bool {
    let flat = (k.in_slope, k.out_slope) == (Some(0.0), Some(0.0));
    flat && !k.split && (k.in_influence, k.out_influence) == (default_influence(), default_influence())
}

/// Whether the limbs are not one straight line. A side without a slope of its own does not say.
pub(super) fn bent(k: &Keyframe) -> bool {
    k.in_slope.zip(k.out_slope).is_some_and(|(a, b)| (a - b).abs() > 1e-6 * (1.0 + a.abs().max(b.abs())))
}

/// The two inner control points of the segment `a` to `b`: each one's place in time (0..1) and its slope, `None` where
/// the side runs straight to the other keyframe.
fn controls(a: &Keyframe, b: &Keyframe) -> (Option<(f64, f64)>, Option<(f64, f64)>) {
    let out = match a.out_slope.and_then(finite_slope) {
        Some(slope) => Some((influence(a.out_influence), slope)),
        None => eases(a.interp, HandleSide::Out).then(|| (a.out_influence.clamp(0.01, 1.0), 0.0)),
    };
    let into = match b.in_slope.and_then(finite_slope) {
        Some(slope) => Some((influence(b.in_influence), slope)),
        None => (eases(b.interp, HandleSide::In) || eases_the_next(a)).then(|| (b.in_influence.clamp(0.01, 1.0), 0.0)),
    };
    (out, into)
}

/// A segment as a cubic in seconds from its start and in value from its start.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cubic {
    pub t: [f64; 4],
    pub v: [f64; 4],
}

impl Cubic {
    /// The segment `a` to `b`, along which the value goes `length`.
    pub fn new(a: &Keyframe, b: &Keyframe, length: f64) -> Self {
        let span = seconds(b.time - a.time);
        let (out, into) = controls(a, b);
        let (t1, v1) = out.map_or((span / 3.0, length / 3.0), |(x, slope)| (x * span, slope * x * span));
        let (t2, v2) = into.map_or((span * 2.0 / 3.0, length * 2.0 / 3.0), |(x, slope)| (span - x * span, length - slope * x * span));
        Self { t: [0.0, t1, t2, span], v: [0.0, v1, v2, length] }
    }
    fn value_at(&self, u: f64) -> f64 {
        let span = self.t[3];
        let s = curve_parameter(self.t[1] / span, self.t[2] / span, u);
        let r = 1.0 - s;
        3.0 * r * r * s * self.v[1] + 3.0 * r * s * s * self.v[2] + s * s * s * self.v[3]
    }
    /// The part from `from` to `to`, in seconds on the same clock.
    pub fn part(&self, from: f64, to: f64) -> Self {
        let span = self.t[3];
        let parameter = |t: f64| match t / span {
            u if u <= 0.0 => 0.0,
            u if u >= 1.0 => 1.0,
            u => curve_parameter(self.t[1] / span, self.t[2] / span, u),
        };
        let (from, to) = (parameter(from), parameter(to));
        // the blossom of the cubic at the two ends of the part
        let at = |c: &[f64; 4], [a, b, d]: [f64; 3]| {
            let mix = |x: f64, y: f64, s: f64| x + (y - x) * s;
            let first = [mix(c[0], c[1], a), mix(c[1], c[2], a), mix(c[2], c[3], a)];
            mix(mix(first[0], first[1], b), mix(first[1], first[2], b), d)
        };
        let points = |c: &[f64; 4]| [at(c, [from; 3]), at(c, [from, from, to]), at(c, [from, to, to]), at(c, [to; 3])];
        Self { t: points(&self.t), v: points(&self.v) }
    }
    /// Reach (0..1 of the span) and slope of the two limbs.
    pub fn limbs(&self) -> [(f64, f64); 2] {
        let span = self.t[3] - self.t[0];
        let limb = |i: usize, j: usize| {
            let reach = self.t[j] - self.t[i];
            (influence(reach / span), finite_slope((self.v[j] - self.v[i]) / reach).unwrap_or(0.0))
        };
        [limb(0, 1), limb(2, 3)]
    }
}

/// The kind that eases the other side.
fn mirrored_kind(interp: Interpolation) -> Interpolation {
    match interp {
        Interpolation::EaseIn => Interpolation::EaseOut,
        Interpolation::EaseOut => Interpolation::EaseIn,
        other => other,
    }
}

/// Turns the curve through `keys` round in time between `from` and `to`.
fn mirror(keys: &mut [Keyframe], from: Tick, to: Tick) {
    let old = keys.to_vec();
    let count = old.len();
    let held = |k: Option<&Keyframe>| k.is_some_and(|k| k.interp == Interpolation::Hold);
    for (n, (k, was)) in keys.iter_mut().zip(old.iter().rev()).enumerate() {
        // a rise is a fall the other way round; a speed along a path has no sign
        let turned = |slope: Option<f64>| if matches!(was.value, ParamValue::Float(_)) { slope.map(|s| -s) } else { slope };
        *k = Keyframe {
            time: from + (to - was.time),
            value: was.value.clone(),
            interp: mirrored_kind(was.interp),
            out_influence: was.in_influence,
            in_influence: was.out_influence,
            out_slope: turned(was.in_slope),
            in_slope: turned(was.out_slope),
            split: was.split,
        };
        // Hold belongs to the piece after a keyframe: it goes along with the piece, and the one after the last stays
        let piece = if n + 1 < count { old.get(count - n - 2) } else { old.last() };
        if held(piece) {
            k.interp = Interpolation::Hold;
        } else if k.interp == Interpolation::Hold {
            k.interp = if k.in_slope.is_some() && k.out_slope.is_some() { Interpolation::Bezier } else { Interpolation::Linear };
        }
    }
    // A Bezier keyframe without slopes also eases the arrival at the next one, which now is the keyframe before it.
    for (n, was) in old.windows(2).rev().enumerate() {
        let ([a, b], Some([start, end])) = (was, keys.get_mut(n..n + 2)) else { continue };
        if start.interp == Interpolation::Hold {
            continue;
        }
        let (out, into) = controls(a, b);
        let (now_out, now_into) = controls(start, end);
        let way = match (&start.value, &end.value) {
            (ParamValue::Float(from), ParamValue::Float(to)) => to - from,
            (from, to) => way(from, to),
        };
        let straight = (default_influence(), way / seconds(end.time - start.time));
        if into.is_some() != now_out.is_some() {
            let (reach, slope) = into.map_or(straight, |(reach, _)| (reach, 0.0));
            (start.out_influence, start.out_slope) = (reach, finite_slope(slope));
        }
        if out.is_some() != now_into.is_some() {
            let (reach, slope) = out.map_or(straight, |(reach, _)| (reach, 0.0));
            (end.in_influence, end.in_slope) = (reach, finite_slope(slope));
        }
    }
}

/// How far the value has gone from `a` at `u` (0..1) of the segment to `b`, `length` being the whole way. `None` where
/// neither keyframe has a slope there: such a segment is drawn by [`ease`], as it always was.
pub(super) fn travel(a: &Keyframe, b: &Keyframe, u: f64, length: f64) -> Option<f64> {
    if a.out_slope.is_none() && b.in_slope.is_none() {
        return None;
    }
    let straight = length * u;
    if b.time <= a.time || !length.is_finite() {
        return Some(straight);
    }
    let v = Cubic::new(a, b, length).value_at(u);
    Some(if v.is_finite() { v } else { straight })
}

/// [`travel`] as a part (0..1) of the way between two values of several numbers.
pub(super) fn travelled(a: &Keyframe, b: &Keyframe, u: f64, from: &[f64], to: &[f64]) -> f64 {
    if a.out_slope.is_none() && b.in_slope.is_none() {
        return ease(a, b, u);
    }
    let length = distance(from, to);
    if length <= 0.0 {
        return 0.0;
    }
    let part = travel(a, b, u, length).unwrap_or(length * u) / length;
    if !part.is_finite() {
        return u;
    }
    // a colour or a mask path has no "beyond" its keyframes
    if matches!(a.value, ParamValue::Vec2(_)) { part } else { part.clamp(0.0, 1.0) }
}

fn distance(from: &[f64], to: &[f64]) -> f64 {
    from.iter().zip(to).map(|(a, b)| (b - a) * (b - a)).sum::<f64>().sqrt()
}

/// The way from one value to the next: signed for a number, its length for a point, a colour or a path.
fn way(a: &ParamValue, b: &ParamValue) -> f64 {
    match (a, b) {
        (ParamValue::Float(a), ParamValue::Float(b)) => b - a,
        _ => distance(&a.components(), &b.components()),
    }
}

impl Param {
    /// The limb of the keyframe at `index` on that side, or `None` where the curve has none: past the ends, along a
    /// held piece and at a side that is not eased.
    pub fn limb(&self, index: usize, side: HandleSide) -> Option<Limb> {
        let (a, b) = self.segment(index, side)?;
        let (out, into) = controls(a, b);
        let (reach, slope) = if side == HandleSide::Out { out? } else { into? };
        Some(Limb { length: Tick(((b.time - a.time).0 as f64 * reach).round() as i64), slope })
    }

    /// The two keyframes of the curve on that side of the keyframe at `index`.
    fn segment(&self, index: usize, side: HandleSide) -> Option<(&Keyframe, &Keyframe)> {
        let first = if side == HandleSide::Out { index } else { index.checked_sub(1)? };
        let (a, b) = (self.keyframes.get(first)?, self.keyframes.get(first.checked_add(1)?)?);
        (a.interp != Interpolation::Hold && a.value.interpolates() && b.time > a.time).then_some((a, b))
    }

    /// Drags the limb on one side of the keyframe at `index` to reach `length` at `slope`. The other limb follows in a
    /// straight line, as steep and as long, unless the keyframe is split; either one ends at its neighbour at most.
    /// Without a `length` only the slope changes: each limb reaches as far as it did. `false` when there is no limb to
    /// move.
    pub fn move_handle(&mut self, index: usize, side: HandleSide, length: impl Into<Option<Tick>>, slope: f64, mode: HandleMode) -> bool {
        let length = length.into();
        if self.limb(index, side).is_none() {
            return false;
        }
        let Some(key) = self.keyframes.get(index) else { return false };
        let Some(slope) = finite_slope(slope) else { return false };
        // a speed along a path has no sign
        let slope = if matches!(key.value, ParamValue::Float(_)) { slope } else { slope.max(0.0) };
        let other = side.other();
        let (split, held) = (key.split, key.interp == Interpolation::Hold);
        let other_eases = eases(key.interp, other);
        let together = match mode {
            HandleMode::Keep => !split && other_eases,
            HandleMode::Split => false,
            HandleMode::Join => !(held && other == HandleSide::Out),
        };
        self.set_limb(index, side, length, slope);
        if together {
            self.set_limb(index, other, length, slope);
        }
        if let Some(key) = self.keyframes.get_mut(index) {
            match mode {
                HandleMode::Keep => {}
                HandleMode::Split => key.split = other_eases,
                HandleMode::Join => {
                    key.split = false;
                    if together && !other_eases && !held {
                        key.interp = Interpolation::Bezier;
                    }
                }
            }
        }
        true
    }

    fn set_limb(&mut self, index: usize, side: HandleSide, length: Option<Tick>, slope: f64) {
        let reach = length.zip(self.segment(index, side)).map(|(length, (a, b))| influence(length.0.max(1) as f64 / (b.time - a.time).0 as f64));
        // a Bezier keyframe without slopes also eased the arrival at the next one: that end stays as it is drawn
        if side == HandleSide::Out
            && self.keyframes.get(index).is_some_and(eases_the_next)
            && let Some(next) = self.keyframes.get_mut(index.saturating_add(1))
            && next.in_slope.is_none()
            && !eases(next.interp, HandleSide::In)
        {
            next.in_slope = Some(0.0);
        }
        let Some(key) = self.keyframes.get_mut(index) else { return };
        let (stored_slope, stored_reach) = match side {
            HandleSide::In => (&mut key.in_slope, &mut key.in_influence),
            HandleSide::Out => (&mut key.out_slope, &mut key.out_influence),
        };
        // an eased side without a slope is drawn with at least a hundredth of the gap
        let drawn = if stored_slope.is_none() { influence(*stored_reach).max(0.01) } else { *stored_reach };
        *stored_reach = reach.unwrap_or(drawn);
        *stored_slope = Some(slope);
    }

    /// Changes the kind of the keyframe at `index`; see [`Self::set_interpolations`].
    pub fn set_interpolation(&mut self, index: usize, interp: Interpolation) {
        self.set_interpolations(&[index], interp);
    }

    /// Changes the kind of the keyframes at `indices`. One that becomes Bezier is made smooth: its limbs are joined and
    /// follow the way through its neighbours, flat at an end and at a peak, and no steeper than keeps the curve between
    /// the values of its keyframes. One that already has slopes keeps them, unless its limbs are joined, flat and of the
    /// default length: that is what an end or a peak gets, and the way through it can have changed since. A slope on one
    /// side alone stays too ([`Self::pair_limb`]). A keyframe without a slope of its own becomes smooth, also a Bezier
    /// one from before slopes whose flat limbs are longer. The other kinds have none.
    pub fn set_interpolations(&mut self, indices: &[usize], interp: Interpolation) {
        let smooth = eases(interp, HandleSide::In) && eases(interp, HandleSide::Out);
        for &i in indices {
            if smooth {
                self.pair_limb(i);
            }
            if let Some(k) = self.keyframes.get_mut(i) {
                k.interp = interp;
            }
        }
        for &i in indices {
            if smooth {
                let slope = self.smooth_slope(i);
                if let Some(k) = self.keyframes.get_mut(i)
                    && (k.in_slope.is_none() || k.out_slope.is_none() || untouched(k))
                {
                    (k.in_slope, k.out_slope, k.split) = (Some(slope), Some(slope), false);
                }
                continue;
            }
            if let Some(k) = self.keyframes.get_mut(i) {
                if k.in_slope.take().is_some() | k.out_slope.take().is_some() {
                    (k.in_influence, k.out_influence) = (default_influence(), default_influence());
                }
                k.split = false;
            }
            // the ease this keyframe gave the next one goes with it
            if let Some(next) = i.checked_add(1).and_then(|i| self.keyframes.get_mut(i))
                && !eases(next.interp, HandleSide::In)
                && next.in_slope.take().is_some()
            {
                next.in_influence = default_influence();
            }
        }
    }

    /// Before the keyframe at `index` becomes Bezier: where only one of its sides has a slope of its own, the other one
    /// gets its limb. A split keyframe's stays flat, as it is drawn; else it is as steep, and the two are one line.
    fn pair_limb(&mut self, index: usize) {
        let Some(k) = self.keyframes.get(index) else { return };
        // a flat limb where this kind has none came from the keyframe before: `set_limb` of that one put it there
        let own = |side, slope: Option<f64>| slope.filter(|s| *s != 0.0 || eases(k.interp, side));
        let (other, slope) = match (own(HandleSide::In, k.in_slope), own(HandleSide::Out, k.out_slope)) {
            (Some(slope), None) => (HandleSide::Out, slope),
            (None, Some(slope)) => (HandleSide::In, slope),
            _ => return,
        };
        let slope = if k.split { 0.0 } else { slope };
        self.set_limb(index, other, None, slope);
    }

    /// The slope at which the curve flows through the keyframe at `index`.
    fn smooth_slope(&self, index: usize) -> f64 {
        let (Some((a, k)), Some((_, b))) = (self.segment(index, HandleSide::In), self.segment(index, HandleSide::Out)) else { return 0.0 };
        let (before, after) = (seconds(k.time - a.time), seconds(b.time - k.time));
        let (came, goes) = (way(&a.value, &k.value), way(&k.value, &b.value));
        let turns_back = match k.value {
            ParamValue::Float(_) => came * goes <= 0.0,
            _ => {
                let (a, k, b) = (a.value.components(), k.value.components(), b.value.components());
                a.iter().zip(&k).zip(&b).map(|((a, k), b)| (k - a) * (b - k)).sum::<f64>() < 0.0
            }
        };
        if turns_back {
            return 0.0;
        }
        // three times the straight slope, and no limb past the neighbour's value: the curve can't overshoot
        let limit = |way: f64, time: f64, reach: f64| (way / time).abs() * (1.0 / influence(reach)).min(3.0);
        let limit = limit(came, before, k.in_influence).min(limit(goes, after, k.out_influence));
        let slope = (came + goes) / (before + after);
        finite_slope(slope.signum() * slope.abs().min(limit)).unwrap_or(0.0)
    }

    /// Runs the part of the curve from `from` to `to` backwards: each keyframe in it goes as far from the other end and
    /// its two limbs change sides. X and Y with keyframes of their own both turn round between the same ends. `false`
    /// when there is no keyframe to turn round.
    pub fn mirror_keyframes(&mut self, from: Tick, to: Tick) -> bool {
        let mut any = false;
        for lane in self.lanes_mut() {
            let start = lane.keyframes.partition_point(|k| k.time < from);
            let end = lane.keyframes.partition_point(|k| k.time <= to);
            if let Some(keys) = lane.keyframes.get_mut(start..end).filter(|keys| !keys.is_empty()) {
                mirror(keys, from, to);
                any = true;
            }
        }
        any
    }

    /// Moves every keyframe to `time` of its time, `speed` times as fast as before: the curve keeps its shape.
    pub fn retime(&mut self, speed: f64, time: impl Fn(Tick) -> Tick) {
        for lane in self.lanes_mut() {
            for k in &mut lane.keyframes {
                k.time = time(k.time);
                for slope in [&mut k.in_slope, &mut k.out_slope] {
                    *slope = slope.and_then(|s| finite_slope(s * speed));
                }
            }
        }
    }

    /// After the values went through `f`: the slopes in the new units. `before` holds the values as they were. Limbs of a
    /// point that are no longer one line, or are one again, are split or joined with it.
    pub(super) fn rescale_slopes(&mut self, before: &[ParamValue], f: &impl Fn(ParamValue) -> ParamValue) {
        for i in 0..self.keyframes.len() {
            let ratio = |j: Option<usize>| {
                let (now, near) = (self.keyframes.get(i)?, self.keyframes.get(j?)?);
                let (old, old_near) = (before.get(i)?, before.get(j?)?);
                if let ParamValue::Float(v) = *old {
                    return Some(f(ParamValue::Float(v + 1.0)).as_f64()? - f(ParamValue::Float(v)).as_f64()?);
                }
                let way_before = way(old, old_near);
                (way_before > 0.0).then(|| way(&now.value, &near.value) / way_before)
            };
            let (into, out) = (ratio(i.checked_sub(1)), ratio(Some(i + 1)));
            let (into, out) = (into.or(out).unwrap_or(1.0), out.or(into).unwrap_or(1.0));
            if let Some(k) = self.keyframes.get_mut(i) {
                let was_bent = bent(k);
                k.in_slope = k.in_slope.and_then(|s| finite_slope(s * into));
                k.out_slope = k.out_slope.and_then(|s| finite_slope(s * out));
                if bent(k) != was_bent {
                    k.split = !was_bent;
                }
            }
        }
    }
}
