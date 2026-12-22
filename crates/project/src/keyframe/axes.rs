//! A point whose X and Y are animated apart.
use super::curve::{Cubic, bent};
use super::{HandleSide, Interpolation, Keyframe, Param, ParamValue, default_influence};
use filmcraft_geom::Vec2;
use filmcraft_time::Tick;
use serde::Deserialize;

/// One coordinate of a point parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

impl Axis {
    pub const ALL: [Axis; 2] = [Axis::X, Axis::Y];
    fn of(self, v: Vec2) -> f64 {
        match self {
            Axis::X => v.x,
            Axis::Y => v.y,
        }
    }
    /// How commands name this coordinate of a point parameter: `position.x`.
    pub fn id(self) -> &'static str {
        match self {
            Axis::X => "x",
            Axis::Y => "y",
        }
    }
    /// The parameter and coordinate `id` names, if it names one.
    pub fn split_id(id: &str) -> Option<(&str, Axis)> {
        let (param, axis) = id.rsplit_once('.')?;
        Axis::ALL.into_iter().find(|a| a.id() == axis).map(|a| (param, a))
    }
}

/// Reads the coordinates of a separated point. Two parameters that are not both plain numbers are left out: the point is
/// still, at its own value. A list of another length is refused, as any malformed value is.
pub(super) fn safe_axes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Box<[Param; 2]>>, D::Error> {
    let axes = Option::<Box<[Param; 2]>>::deserialize(d)?;
    let number = |v: &ParamValue| matches!(v, ParamValue::Float(_));
    Ok(axes.filter(|axes| axes.iter().all(|a| a.axes.is_none() && number(&a.value) && a.keyframes.iter().all(|k| number(&k.value)))))
}

impl Param {
    /// Whether X and Y have their own keyframes.
    pub fn is_separated(&self) -> bool {
        self.separated().is_some()
    }

    pub(super) fn separated(&self) -> Option<&[Param; 2]> {
        // a damaged project can put axes on a number, or on a point that also has keyframes of its own
        self.axes.as_deref().filter(|_| self.keyframes.is_empty() && matches!(self.value, ParamValue::Vec2(_)))
    }

    /// The parameters that hold this one's keyframes: its coordinates when they are separated, else itself.
    pub fn lanes(&self) -> &[Param] {
        match self.separated() {
            Some(axes) => axes,
            None => std::slice::from_ref(self),
        }
    }

    /// [`Self::lanes`], to change.
    pub fn lanes_mut(&mut self) -> &mut [Param] {
        if self.is_separated() { self.axes.as_deref_mut().map(|a| &mut a[..]).unwrap_or_default() } else { std::slice::from_mut(self) }
    }

    /// One coordinate as a number with its own keyframes and curve, whether or not the coordinates are separated.
    /// Where the way bends, the limbs of a coordinate are not one line, and its keyframe is split. `None` for anything but
    /// a point.
    pub fn axis(&self, axis: Axis) -> Option<Param> {
        if let Some([x, y]) = self.separated() {
            return Some(if axis == Axis::X { x.clone() } else { y.clone() });
        }
        let value = |v: &ParamValue| v.as_vec2().map(|v| axis.of(v));
        let values = self.keyframes.iter().map(|k| value(&k.value)).collect::<Option<Vec<_>>>()?;
        let mut keyframes = Vec::with_capacity(values.len());
        // how much of the speed along the piece before and after goes to this coordinate
        let share = |i: usize, j: usize| {
            let (a, b) = (self.keyframes.get(i)?.value.as_vec2()?, self.keyframes.get(j)?.value.as_vec2()?);
            let (way, length) = (axis.of(b - a), (b - a).length());
            Some(if length > 0.0 { way / length } else { 0.0 })
        };
        for (i, (k, v)) in self.keyframes.iter().zip(&values).enumerate() {
            let (into, out) = (i.checked_sub(1).and_then(|before| share(before, i)), share(i, i + 1));
            let part = |slope: Option<f64>, share: Option<f64>| slope.map(|s| s * share.unwrap_or(0.0));
            let mut key =
                Keyframe { value: ParamValue::Float(*v), in_slope: part(k.in_slope, into.or(out)), out_slope: part(k.out_slope, out.or(into)), ..k.clone() };
            key.split |= bent(&key);
            keyframes.push(key);
        }
        let still = value(&self.value)?;
        let still = if still.is_finite() { still } else { values.first().copied().unwrap_or(still) };
        Some(Param::animated(ParamValue::Float(still), keyframes))
    }

    /// Gives X and Y their own keyframes. The point moves as before. `false` when it has them already, is no point, or
    /// has no known place yet.
    pub fn separate(&mut self) -> bool {
        if self.is_separated() {
            return false;
        }
        let (Some(x), Some(y)) = (self.axis(Axis::X), self.axis(Axis::Y)) else { return false };
        let known = |v: &ParamValue| v.as_f64().is_some_and(f64::is_finite);
        if ![&x, &y].into_iter().all(|a| known(&a.value) && a.keyframes.iter().all(|k| known(&k.value))) {
            return false;
        }
        self.keyframes.clear();
        self.axes = Some(Box::new([x, y]));
        true
    }

    /// Gives X and Y the same keyframes again, one at every time either had one. Where the two curves have the same
    /// shape, the point moves as before; elsewhere one curve for both comes as near as it can.
    pub fn link(&mut self) -> bool {
        let Some([x, y]) = self.separated() else { return false };
        let joined = if same_shape(x, y) { link_alike(x, y) } else { link_apart(x, y) };
        *self = joined;
        true
    }

    /// A separated point without any keyframe left is a still point.
    pub fn rejoin_when_still(&mut self) {
        if self.is_separated() && !self.is_animated() {
            self.link();
        }
    }
}

fn point(x: &Param, y: &Param, t: Tick) -> Vec2 {
    Vec2::new(x.scalar_at(t), y.scalar_at(t))
}

/// Whether the two coordinates run through the same curve, scaled: keyframes at the same times, eased the same. Where the
/// way bends only one of them can be split.
fn same_shape(x: &Param, y: &Param) -> bool {
    x.keyframes.len() == y.keyframes.len()
        && x.keyframes.iter().zip(&y.keyframes).all(|(a, b)| {
            (a.time, a.interp) == (b.time, b.interp)
                && (a.in_influence, a.out_influence) == (b.in_influence, b.out_influence)
                && (a.in_slope.is_some(), a.out_slope.is_some()) == (b.in_slope.is_some(), b.out_slope.is_some())
        })
}

/// The unit direction from `a` to `b`, or none.
fn direction(a: Vec2, b: Vec2) -> Option<Vec2> {
    let length = (b - a).length();
    (length > 0.0).then(|| (b - a) * (1.0 / length))
}

fn along(speed: Vec2, direction: Option<Vec2>) -> f64 {
    direction.map_or(0.0, |d| speed.x * d.x + speed.y * d.y)
}

fn link_alike(x: &Param, y: &Param) -> Param {
    let places: Vec<Vec2> = x.keyframes.iter().map(|k| point(x, y, k.time)).collect();
    let mut keyframes = Vec::with_capacity(places.len());
    for (i, ((a, b), &place)) in x.keyframes.iter().zip(&y.keyframes).zip(&places).enumerate() {
        let into = i.checked_sub(1).and_then(|i| places.get(i)).and_then(|&from| direction(from, place));
        let out = places.get(i + 1).and_then(|&to| direction(place, to));
        let speed = |x: Option<f64>, y: Option<f64>, way: Option<Vec2>| x.zip(y).map(|(x, y)| along(Vec2::new(x, y), way));
        let mut key = Keyframe {
            value: ParamValue::Vec2(place),
            in_slope: speed(a.in_slope, b.in_slope, into.or(out)),
            out_slope: speed(a.out_slope, b.out_slope, out.or(into)),
            ..a.clone()
        };
        // a coordinate split without a bend was split by hand; one with a bend can be so from the corner alone
        key.split = bent(&key) || [a, b].into_iter().any(|k| k.split && !bent(k));
        keyframes.push(key);
    }
    let still = places.first().copied().unwrap_or_else(|| point(x, y, Tick::ZERO));
    Param::animated(ParamValue::Vec2(still), keyframes)
}

/// What one coordinate does between two times with no keyframe of its own inside.
enum Piece {
    Still,
    /// It waits, and jumps at the end.
    Held,
    Straight(Cubic),
    Curved(Cubic),
}

fn piece(lane: &Param, from: Tick, to: Tick) -> Piece {
    let after = lane.keyframes.partition_point(|k| k.time <= from);
    let (Some(a), Some(b)) = (after.checked_sub(1).and_then(|i| lane.keyframes.get(i)), lane.keyframes.get(after)) else { return Piece::Still };
    let (va, vb) = (a.value.as_f64().unwrap_or(0.0), b.value.as_f64().unwrap_or(0.0));
    if a.interp == Interpolation::Hold {
        return if va == vb || b.time > to { Piece::Still } else { Piece::Held };
    }
    let limbs = [lane.limb(after - 1, HandleSide::Out), lane.limb(after, HandleSide::In)];
    // between two equal values only a limb that is not flat moves it
    if va == vb && limbs.iter().flatten().all(|limb| limb.slope == 0.0) {
        return Piece::Still;
    }
    let straight = limbs.iter().all(Option::is_none);
    let seconds = |t: Tick| (t - a.time).0 as f64 / filmcraft_time::TICKS_PER_SECOND as f64;
    let part = Cubic::new(a, b, vb - va).part(seconds(from), seconds(to));
    if straight { Piece::Straight(part) } else { Piece::Curved(part) }
}

fn link_apart(x: &Param, y: &Param) -> Param {
    let mut times: Vec<Tick> = x.keyframes.iter().chain(&y.keyframes).map(|k| k.time).collect();
    times.sort();
    times.dedup();
    let mut keyframes: Vec<Keyframe> = times.iter().map(|&t| Keyframe::new(t, ParamValue::Vec2(point(x, y, t)))).collect();
    for i in 1..keyframes.len() {
        let [a, b] = &mut keyframes[i - 1..=i] else { continue };
        let pieces = [piece(x, a.time, b.time), piece(y, a.time, b.time)];
        let curved = pieces.iter().any(|p| matches!(p, Piece::Curved(_)));
        if pieces.iter().all(|p| matches!(p, Piece::Still | Piece::Held)) {
            if a.value != b.value {
                a.interp = Interpolation::Hold;
            }
            continue;
        }
        if !curved {
            continue;
        }
        let limbs = pieces.each_ref().map(|p| match p {
            Piece::Straight(c) | Piece::Curved(c) => Some(c.limbs()),
            Piece::Still | Piece::Held => None,
        });
        let way = a.value.as_vec2().zip(b.value.as_vec2()).and_then(|(a, b)| direction(a, b));
        let limb = |end: usize| {
            let [x, y] = limbs.map(|l| l.map(|l| l[end]));
            let reach = match (x, y) {
                (Some((x, _)), Some((y, _))) if (x - y).abs() > 1e-9 => default_influence(),
                (Some((reach, _)), _) | (None, Some((reach, _))) => reach,
                (None, None) => default_influence(),
            };
            (reach, along(Vec2::new(x.map_or(0.0, |l| l.1), y.map_or(0.0, |l| l.1)), way))
        };
        let ((out_reach, out), (in_reach, into)) = (limb(0), limb(1));
        (a.interp, a.out_influence, a.out_slope) = (Interpolation::Bezier, out_reach, Some(out));
        (b.interp, b.in_influence, b.in_slope) = (Interpolation::Bezier, in_reach, Some(into));
    }
    // a Bezier keyframe has two limbs: a straight or held side gets one that keeps it as it is
    let straight: Vec<Option<f64>> = keyframes
        .windows(2)
        .map(|k| {
            let (a, b) = (k[0].value.as_vec2()?, k[1].value.as_vec2()?);
            Some((b - a).length() / ((k[1].time - k[0].time).0 as f64 / filmcraft_time::TICKS_PER_SECOND as f64))
        })
        .collect();
    for (i, k) in keyframes.iter_mut().enumerate() {
        if k.interp != Interpolation::Bezier {
            continue;
        }
        let into = i.checked_sub(1).and_then(|i| straight.get(i).copied().flatten());
        let out = straight.get(i).copied().flatten();
        let (a, b) = (k.in_slope.or(into).or(k.out_slope), k.out_slope.or(out).or(k.in_slope));
        (k.in_slope, k.out_slope) = (a, b);
        k.split = bent(k);
    }
    let still = keyframes.first().map(|k| k.value.clone()).unwrap_or_else(|| ParamValue::Vec2(point(x, y, Tick::ZERO)));
    Param::animated(still, keyframes)
}
