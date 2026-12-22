//! Keyframed parameters.
//!
//! A parameter is a static value or a list of keyframes (clip-relative ticks). Interpolation per
//! keyframe governs the segment leaving it: Linear, Hold, Bezier (with influence/speed handles),
//! Auto Bezier, Continuous Bezier, Ease In/Out (Bezier presets) — Premiere's temporal set.

use filmcraft_geom::Vec2;
use filmcraft_time::Tick;
use serde::{Deserialize, Serialize};

mod axes;
mod curve;
#[cfg(test)]
mod tests;

pub use axes::Axis;
pub use curve::{HandleMode, HandleSide, Limb};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ParamValue {
    Float(f64),
    /// A point. A coordinate may be NaN: point parameters use NaN for "auto" (the frame or source
    /// centre) until [`crate::resolve_auto_points`] fills it in. JSON has no NaN and writes it as
    /// `null`, so `null` reads back as NaN here, and only here: a `null` coordinate anywhere else
    /// in a project (a mask vertex, a layer rectangle) is still a damaged file.
    Vec2(#[serde(deserialize_with = "point_or_auto")] Vec2),
    Color([f32; 4]),
    Bool(bool),
    Choice(u32),
    Text(String),
    /// Curve control points (x, y) in 0..1, sorted by x (Color Grading curves).
    Curve(Vec<[f32; 2]>),
    /// A mask path (Bézier vertices in clip pixels); interpolates vertex-wise.
    Path(crate::mask::MaskPath),
}

/// "Auto" (NaN) equals "auto" in a point, as any other stored value equals itself, so a project read
/// twice from one file compares equal.
impl PartialEq for ParamValue {
    fn eq(&self, other: &Self) -> bool {
        let coordinate = |a: f64, b: f64| a == b || (a.is_nan() && b.is_nan());
        match self {
            Self::Float(a) => matches!(other, Self::Float(b) if a == b),
            Self::Vec2(a) => matches!(other, Self::Vec2(b) if coordinate(a.x, b.x) && coordinate(a.y, b.y)),
            Self::Color(a) => matches!(other, Self::Color(b) if a == b),
            Self::Bool(a) => matches!(other, Self::Bool(b) if a == b),
            Self::Choice(a) => matches!(other, Self::Choice(b) if a == b),
            Self::Text(a) => matches!(other, Self::Text(b) if a == b),
            Self::Curve(a) => matches!(other, Self::Curve(b) if a == b),
            Self::Path(a) => matches!(other, Self::Path(b) if a == b),
        }
    }
}

/// Read a point parameter's value, taking a `null` coordinate as NaN ("auto").
fn point_or_auto<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec2, D::Error> {
    fn nan_if_null<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        Ok(Option::<f64>::deserialize(d)?.unwrap_or(f64::NAN))
    }
    #[derive(Deserialize)]
    struct Point {
        #[serde(deserialize_with = "nan_if_null")]
        x: f64,
        #[serde(deserialize_with = "nan_if_null")]
        y: f64,
    }
    let p = Point::deserialize(d)?;
    Ok(Vec2::new(p.x, p.y))
}

impl ParamValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            ParamValue::Float(v) => Some(*v),
            ParamValue::Choice(c) => Some(*c as f64),
            ParamValue::Bool(b) => Some(*b as u8 as f64),
            _ => None,
        }
    }
    pub fn as_vec2(&self) -> Option<Vec2> {
        match self {
            ParamValue::Vec2(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_color(&self) -> Option<[f32; 4]> {
        match self {
            ParamValue::Color(c) => Some(*c),
            _ => None,
        }
    }
    pub fn as_curve(&self) -> Option<&[[f32; 2]]> {
        match self {
            ParamValue::Curve(c) => Some(c),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            ParamValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
    /// Whether values of this kind can be interpolated (others hold).
    pub fn interpolates(&self) -> bool {
        matches!(self, ParamValue::Float(_) | ParamValue::Vec2(_) | ParamValue::Color(_) | ParamValue::Path(_))
    }
    pub fn as_path(&self) -> Option<&crate::mask::MaskPath> {
        match self {
            ParamValue::Path(p) => Some(p),
            _ => None,
        }
    }
    fn components(&self) -> Vec<f64> {
        match self {
            ParamValue::Float(v) => vec![*v],
            ParamValue::Vec2(v) => vec![v.x, v.y],
            ParamValue::Color(c) => c.iter().map(|&x| x as f64).collect(),
            ParamValue::Path(p) => p.components(),
            _ => vec![],
        }
    }
    fn from_components(template: &ParamValue, c: &[f64]) -> ParamValue {
        match template {
            ParamValue::Float(_) => ParamValue::Float(c[0]),
            ParamValue::Vec2(_) => ParamValue::Vec2(Vec2::new(c[0], c[1])),
            ParamValue::Color(_) => ParamValue::Color([c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32]),
            ParamValue::Path(p) => ParamValue::Path(p.with_components(c)),
            other => other.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interpolation {
    #[default]
    Linear,
    Hold,
    Bezier,
    AutoBezier,
    ContinuousBezier,
    EaseIn,
    EaseOut,
}

impl Interpolation {
    pub const ALL: [Interpolation; 7] = [
        Interpolation::Linear,
        Interpolation::Bezier,
        Interpolation::AutoBezier,
        Interpolation::ContinuousBezier,
        Interpolation::Hold,
        Interpolation::EaseIn,
        Interpolation::EaseOut,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Interpolation::Linear => "Linear",
            Interpolation::Hold => "Hold",
            Interpolation::Bezier => "Bezier",
            Interpolation::AutoBezier => "Auto Bezier",
            Interpolation::ContinuousBezier => "Continuous Bezier",
            Interpolation::EaseIn => "Ease In",
            Interpolation::EaseOut => "Ease Out",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    /// Time relative to the start of the track item (clip time).
    pub time: Tick,
    pub value: ParamValue,
    /// Interpolation of the segment leaving this keyframe.
    pub interp: Interpolation,
    /// Temporal ease: influence (0..1) of the outgoing/incoming handles.
    #[serde(default = "default_influence")]
    pub out_influence: f64,
    #[serde(default = "default_influence")]
    pub in_influence: f64,
    /// Slope of the outgoing/incoming limb, in value units per second of the parameter's time; for a point, a colour
    /// or a path, the speed along the way between its keyframes. `None` is an eased side as every project before
    /// slopes has it: flat. Not written while `None`, so a project without slopes keeps its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "curve::safe_slope")]
    pub out_slope: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "curve::safe_slope")]
    pub in_slope: Option<f64>,
    /// The two limbs move on their own instead of staying in one straight line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub split: bool,
}

fn default_influence() -> f64 {
    1.0 / 3.0
}

impl Keyframe {
    pub fn new(time: Tick, value: ParamValue) -> Self {
        Self {
            time,
            value,
            interp: Interpolation::Linear,
            out_influence: default_influence(),
            in_influence: default_influence(),
            out_slope: None,
            in_slope: None,
            split: false,
        }
    }
}

/// A (possibly animated) parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub value: ParamValue,
    /// Sorted by time. Empty = static.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframe>,
    /// A point whose X and Y are animated apart: each coordinate as a number with its own keyframes. `keyframes` is
    /// empty then. Not written while the coordinates share their keyframes.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "axes::safe_axes")]
    pub axes: Option<Box<[Param; 2]>>,
}

impl Param {
    pub fn new(value: ParamValue) -> Self {
        Self { value, keyframes: Vec::new(), axes: None }
    }
    /// A parameter animated by `keyframes` (sorted by time).
    pub fn animated(value: ParamValue, keyframes: Vec<Keyframe>) -> Self {
        Self { value, keyframes, axes: None }
    }
    pub fn is_animated(&self) -> bool {
        self.lanes().iter().any(|lane| !lane.keyframes.is_empty())
    }
    /// Apply `f` to the static value and every keyframe value. The slopes follow, so a curve keeps its shape.
    pub fn map_values(&mut self, f: impl Fn(ParamValue) -> ParamValue) {
        if let Some(axes) = self.axes.as_deref_mut() {
            let ParamValue::Vec2(rest) = self.value else { return };
            for (i, lane) in axes.iter_mut().enumerate() {
                // one coordinate goes through as a point, the other one standing still
                lane.map_lane(|v| {
                    let number = v.as_f64().unwrap_or(0.0);
                    let point = if i == 0 { Vec2::new(number, rest.y) } else { Vec2::new(rest.x, number) };
                    f(ParamValue::Vec2(point)).as_vec2().map_or(v, |p| ParamValue::Float(if i == 0 { p.x } else { p.y }))
                });
            }
        }
        self.map_lane(f);
    }

    fn map_lane(&mut self, f: impl Fn(ParamValue) -> ParamValue) {
        let slopes = self.keyframes.iter().any(|k| k.in_slope.is_some() || k.out_slope.is_some());
        let before: Vec<ParamValue> = if slopes { self.keyframes.iter().map(|k| k.value.clone()).collect() } else { Vec::new() };
        self.value = f(std::mem::replace(&mut self.value, ParamValue::Float(0.0)));
        for k in &mut self.keyframes {
            k.value = f(std::mem::replace(&mut k.value, ParamValue::Float(0.0)));
        }
        if slopes {
            self.rescale_slopes(&before, &f);
        }
    }

    /// Set a value at `t`: updates the static value, or adds/replaces a keyframe when animated.
    pub fn set_at(&mut self, t: Tick, value: ParamValue) {
        self.set_each_at(t, value, |_| t);
    }

    /// [`Self::set_at`] of a value seen at `shown`, in the keyframe `time` picks: X and Y can have one at other times. A
    /// coordinate of a point that is given as it is seen changes in no keyframe. What is seen depends on both coordinates
    /// where the keyframes have slopes: through a drag of one, the other is given as it was seen when the drag came to
    /// `shown` ([`Self::rewind_beside`]).
    pub fn set_each_at(&mut self, shown: Tick, value: ParamValue, time: impl Fn(&Param) -> Tick) {
        if self.is_separated() {
            let Some(point) = value.as_vec2() else { return };
            for (lane, v) in self.lanes_mut().iter_mut().zip([point.x, point.y]) {
                // a coordinate that stays gets no keyframe of its own
                if lane.scalar_at(shown) != v {
                    lane.set_at(time(lane), ParamValue::Float(v));
                }
            }
            return;
        }
        let t = time(self);
        if self.keyframes.is_empty() {
            self.value = value;
            return;
        }
        let value = match (value, self.keyframe_beside(shown, t).map(|k| &k.value)) {
            (ParamValue::Vec2(new), Some(ParamValue::Vec2(own))) => {
                let seen = self.vec2_at(shown);
                ParamValue::Vec2(Vec2::new(if new.x == seen.x { own.x } else { new.x }, if new.y == seen.y { own.y } else { new.y }))
            }
            (value, _) => value,
        };
        match self.keyframes.binary_search_by_key(&t, |k| k.time) {
            Ok(i) => self.keyframes[i].value = value,
            Err(i) => {
                let interp = i.checked_sub(1).and_then(|j| self.keyframes.get(j)).filter(|k| k.out_slope.is_none()).map(|k| k.interp).unwrap_or_default();
                let mut k = Keyframe::new(t, value);
                k.interp = interp;
                self.keyframes.insert(i, k);
            }
        }
    }

    /// The keyframe at `t`, where that is another time than `shown`.
    fn keyframe_beside(&self, shown: Tick, t: Tick) -> Option<&Keyframe> {
        let i = self.keyframes.binary_search_by_key(&t, |k| k.time).ok().filter(|_| t != shown)?;
        self.keyframes.get(i)
    }

    /// Puts the keyframe `time` picks back to its value in `start`, this parameter as a drag began, where it stands at
    /// another time than `shown`. Each update of the drag then goes on from what was there and what was seen at the
    /// start: a keyframe held before it can keep what is seen the same however far the drag went.
    pub fn rewind_beside(&mut self, start: &Param, shown: Tick, time: impl Fn(&Param) -> Tick) {
        for (lane, was) in self.lanes_mut().iter_mut().zip(start.lanes()) {
            let t = time(lane);
            if let Some(own) = was.keyframe_beside(shown, t)
                && let Ok(i) = lane.keyframes.binary_search_by_key(&t, |k| k.time)
            {
                lane.keyframes[i].value = own.value.clone();
            }
        }
    }

    /// Changes what is seen at `shown` from `from` to `to`, in the keyframe `time` picks. A keyframe at another time than
    /// `shown` has a value of its own: that one moves as far, each coordinate of a point by its own way, and a number no
    /// further than its `range`. So a step and the same step back give the first value again. A value that is no number
    /// and no point is set as it is.
    pub fn change_each_at(&mut self, shown: Tick, from: &ParamValue, to: ParamValue, range: Option<(f64, f64)>, time: impl Fn(&Param) -> Tick) {
        if self.is_separated() {
            let (Some(from), Some(to)) = (from.as_vec2(), to.as_vec2()) else { return };
            for (lane, (from, to)) in self.lanes_mut().iter_mut().zip([(from.x, to.x), (from.y, to.y)]) {
                if from != to {
                    lane.change_at(time(lane), shown, &ParamValue::Float(from), ParamValue::Float(to), None);
                }
            }
            return;
        }
        self.change_at(time(self), shown, from, to, range);
    }

    /// [`Self::change_each_at`] of one lane, in its keyframe at `t`.
    fn change_at(&mut self, t: Tick, shown: Tick, from: &ParamValue, to: ParamValue, range: Option<(f64, f64)>) {
        // a point that is still "auto" is no number to go on from
        let moved = |own: f64, from: f64, to: f64| Some(own + (to - from)).filter(|v| v.is_finite()).unwrap_or(to);
        let value = match (self.keyframe_beside(shown, t).map(|k| &k.value), from, &to) {
            (Some(ParamValue::Float(own)), ParamValue::Float(from), ParamValue::Float(to)) => {
                let v = moved(*own, *from, *to);
                ParamValue::Float(range.filter(|(min, max)| min <= max).map_or(v, |(min, max)| v.clamp(min, max)))
            }
            (Some(ParamValue::Vec2(own)), ParamValue::Vec2(from), ParamValue::Vec2(to)) => {
                ParamValue::Vec2(Vec2::new(moved(own.x, from.x, to.x), moved(own.y, from.y, to.y)))
            }
            _ => to,
        };
        self.set_at(t, value);
    }

    /// Toggle animation (the stopwatch): on → one keyframe at `t` with the current value; off → keep value at `t`.
    pub fn toggle_animation(&mut self, t: Tick) {
        if self.is_separated() {
            *self = Param::new(self.value_at(t));
            return;
        }
        if self.keyframes.is_empty() {
            self.keyframes.push(Keyframe::new(t, self.value.clone()));
        } else {
            self.value = self.value_at(t);
            self.keyframes.clear();
        }
    }

    pub fn add_keyframe(&mut self, t: Tick) {
        self.start_keyframe(t, self.value_at(t));
    }

    /// [`Self::add_keyframe`] with the value `shown` there: the curve's, held inside the parameter's range.
    pub fn start_keyframe(&mut self, t: Tick, shown: ParamValue) {
        if self.keyframes.is_empty() {
            self.value = shown.clone();
        }
        self.set_at_force(t, shown);
    }

    /// Add or replace a keyframe at `t` (the parameter becomes animated).
    pub fn put_keyframe(&mut self, t: Tick, value: ParamValue) {
        self.set_at_force(t, value);
    }

    fn set_at_force(&mut self, t: Tick, value: ParamValue) {
        if self.is_separated() {
            self.put_each_at(value, |_| t);
            return;
        }
        match self.keyframes.binary_search_by_key(&t, |k| k.time) {
            Ok(i) => self.keyframes[i].value = value,
            Err(i) => self.keyframes.insert(i, Keyframe::new(t, value)),
        }
    }

    /// [`Self::put_keyframe`] at the time `time` picks: X and Y can have a keyframe at other times.
    pub fn put_each_at(&mut self, value: ParamValue, time: impl Fn(&Param) -> Tick) {
        if self.is_separated() {
            let Some(point) = value.as_vec2() else { return };
            for (lane, v) in self.lanes_mut().iter_mut().zip([point.x, point.y]) {
                lane.set_at_force(time(lane), ParamValue::Float(v));
            }
            return;
        }
        self.set_at_force(time(self), value);
    }

    pub fn remove_keyframe_at(&mut self, t: Tick) -> bool {
        if self.is_separated() {
            let mut removed = false;
            for lane in self.lanes_mut() {
                removed |= lane.remove_keyframe_at(t);
            }
            self.rejoin_when_still();
            return removed;
        }
        if let Ok(i) = self.keyframes.binary_search_by_key(&t, |k| k.time) {
            let removed = self.keyframes.remove(i);
            if self.keyframes.is_empty() {
                self.value = removed.value;
            }
            true
        } else {
            false
        }
    }

    /// The times of its keyframes, X's and Y's together when they are separated.
    pub fn key_times(&self) -> Vec<Tick> {
        let mut times: Vec<Tick> = self.lanes().iter().flat_map(|lane| &lane.keyframes).map(|k| k.time).collect();
        if self.is_separated() {
            times.sort();
            times.dedup();
        }
        times
    }

    pub fn has_keyframe_at(&self, t: Tick) -> bool {
        self.lanes().iter().any(|lane| lane.keyframes.iter().any(|k| k.time == t))
    }

    /// Changes the kind of the keyframes at `times`; see [`Self::set_interpolations`].
    pub fn interpolate_at(&mut self, times: &[Tick], interp: Interpolation) {
        for lane in self.lanes_mut() {
            let keys: Vec<usize> = lane.keyframes.iter().enumerate().filter(|(_, k)| times.contains(&k.time)).map(|(i, _)| i).collect();
            lane.set_interpolations(&keys, interp);
        }
    }

    /// Moves the keyframe at `from` to `to`, over one that is there.
    pub fn move_keyframe(&mut self, from: Tick, to: Tick) {
        for lane in self.lanes_mut() {
            if let Some(i) = lane.keyframes.iter().position(|k| k.time == from) {
                let mut key = lane.keyframes.remove(i);
                key.time = to;
                lane.keyframes.retain(|k| k.time != to);
                let at = lane.keyframes.partition_point(|k| k.time < to);
                lane.keyframes.insert(at, key);
            }
        }
    }

    /// Evaluate at clip time `t`.
    pub fn value_at(&self, t: Tick) -> ParamValue {
        if let Some([x, y]) = self.separated() {
            return ParamValue::Vec2(Vec2::new(x.scalar_at(t), y.scalar_at(t)));
        }
        let k = &self.keyframes;
        if k.is_empty() {
            return self.value.clone();
        }
        if t <= k[0].time {
            return k[0].value.clone();
        }
        let last = &k[k.len() - 1];
        if t >= last.time {
            return last.value.clone();
        }
        let i = match k.binary_search_by_key(&t, |kf| kf.time) {
            Ok(i) => return k[i].value.clone(),
            Err(i) => i - 1,
        };
        let (a, b) = (&k[i], &k[i + 1]);
        if a.interp == Interpolation::Hold || !a.value.interpolates() {
            return a.value.clone();
        }
        let span = (b.time - a.time).0 as f64;
        let u = (t - a.time).0 as f64 / span;
        if let (ParamValue::Float(va), ParamValue::Float(vb)) = (&a.value, &b.value) {
            return ParamValue::Float(between(a, b, u, *va, *vb));
        }
        let ca = a.value.components();
        let cb = b.value.components();
        if ca.len() != cb.len() {
            // e.g. mask paths with different vertex counts: hold
            return a.value.clone();
        }
        let e = curve::travelled(a, b, u, &ca, &cb);
        let c: Vec<f64> = ca.iter().zip(&cb).map(|(x, y)| x + (y - x) * e).collect();
        ParamValue::from_components(&a.value, &c)
    }

    pub fn f64_at(&self, t: Tick) -> f64 {
        self.value_at(t).as_f64().unwrap_or(0.0)
    }

    /// Borrowing text evaluation for read-only observers (the Program monitor's IME producer).
    ///
    /// Text parameters never interpolate, so the result is the applicable static or keyframed
    /// `ParamValue::Text`; an interpolating non-text value yields `None`. Unlike
    /// [`Self::value_at`] this does not clone the document-sized string.
    pub fn text_ref_at(&self, t: Tick) -> Option<&str> {
        fn text(v: &ParamValue) -> Option<&str> {
            match v {
                ParamValue::Text(s) => Some(s.as_str()),
                _ => None,
            }
        }
        let k = &self.keyframes;
        if k.is_empty() {
            return text(&self.value);
        }
        if t <= k[0].time {
            return text(&k[0].value);
        }
        let last = &k[k.len() - 1];
        if t >= last.time {
            return text(&last.value);
        }
        let i = match k.binary_search_by_key(&t, |kf| kf.time) {
            Ok(i) => return text(&k[i].value),
            Err(i) => i - 1,
        };
        // Hold semantics match `value_at`: non-interpolating values (including text) stay until
        // the next keyframe; an interpolating segment never evaluates to text.
        if k[i].interp == Interpolation::Hold || !k[i].value.interpolates() { text(&k[i].value) } else { None }
    }

    /// Allocation-free [`Param::f64_at`] for scalar parameters (Float / Choice / Bool), for
    /// per-sample evaluation in the audio mixer. Non-scalar values evaluate to 0.
    pub fn scalar_at(&self, t: Tick) -> f64 {
        let k = &self.keyframes;
        let s = |v: &ParamValue| v.as_f64().unwrap_or(0.0);
        if k.is_empty() {
            return s(&self.value);
        }
        if t <= k[0].time {
            return s(&k[0].value);
        }
        let last = &k[k.len() - 1];
        if t >= last.time {
            return s(&last.value);
        }
        let i = match k.binary_search_by_key(&t, |kf| kf.time) {
            Ok(i) => return s(&k[i].value),
            Err(i) => i - 1,
        };
        let (a, b) = (&k[i], &k[i + 1]);
        let (va, vb) = (s(&a.value), s(&b.value));
        if a.interp == Interpolation::Hold || !matches!(a.value, ParamValue::Float(_)) {
            return va;
        }
        let u = (t - a.time).0 as f64 / (b.time - a.time).0 as f64;
        between(a, b, u, va, vb)
    }

    pub fn vec2_at(&self, t: Tick) -> Vec2 {
        self.value_at(t).as_vec2().unwrap_or_default()
    }

    /// Previous/next keyframe times for navigation.
    pub fn prev_keyframe(&self, t: Tick) -> Option<Tick> {
        self.lanes().iter().filter_map(|lane| lane.keyframes.iter().rev().map(|k| k.time).find(|&k| k < t)).max()
    }
    pub fn next_keyframe(&self, t: Tick) -> Option<Tick> {
        self.lanes().iter().filter_map(|lane| lane.keyframes.iter().map(|k| k.time).find(|&k| k > t)).min()
    }
}

/// The number at `u` (0..1) of the segment `a` to `b`, whose values are `va` and `vb`.
fn between(a: &Keyframe, b: &Keyframe, u: f64, va: f64, vb: f64) -> f64 {
    match curve::travel(a, b, u, vb - va) {
        Some(way) => va + way,
        None => va + (vb - va) * ease(a, b, u),
    }
}

/// Temporal easing for u∈[0,1] between two keyframes (1D cubic Bezier in time/value space).
fn ease(a: &Keyframe, b: &Keyframe, u: f64) -> f64 {
    let out_ease = matches!(a.interp, Interpolation::Bezier | Interpolation::AutoBezier | Interpolation::ContinuousBezier | Interpolation::EaseOut);
    let in_ease = matches!(b.interp, Interpolation::Bezier | Interpolation::AutoBezier | Interpolation::ContinuousBezier | Interpolation::EaseIn)
        || matches!(a.interp, Interpolation::Bezier | Interpolation::ContinuousBezier);
    if !out_ease && !in_ease {
        return u;
    }
    // Control points in normalized (time, value) space; flat handles = ease (velocity 0).
    let x1 = if out_ease { a.out_influence.clamp(0.01, 1.0) } else { 1.0 / 3.0 };
    let y1 = if out_ease { 0.0 } else { 1.0 / 3.0 };
    let x2 = if in_ease { 1.0 - b.in_influence.clamp(0.01, 1.0) } else { 2.0 / 3.0 };
    let y2 = if in_ease { 1.0 } else { 2.0 / 3.0 };
    cubic_bezier_y_for_x(x1, y1, x2, y2, u)
}

/// Solve a CSS-style cubic-bezier(x1,y1,x2,y2) for y at x (Newton + bisection).
pub fn cubic_bezier_y_for_x(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let s = curve_parameter(x1, x2, x);
    3.0 * (1.0 - s) * (1.0 - s) * s * y1 + 3.0 * (1.0 - s) * s * s * y2 + s * s * s
}

/// Where along a cubic with the inner control points `x1` and `x2` its x is `x`.
fn curve_parameter(x1: f64, x2: f64, x: f64) -> f64 {
    let bx = |s: f64| 3.0 * (1.0 - s) * (1.0 - s) * s * x1 + 3.0 * (1.0 - s) * s * s * x2 + s * s * s;
    let dbx = |s: f64| 3.0 * (1.0 - s) * (1.0 - s) * x1 + 6.0 * (1.0 - s) * s * (x2 - x1) + 3.0 * s * s * (1.0 - x2);
    let mut s = x;
    for _ in 0..8 {
        let d = dbx(s);
        if d.abs() < 1e-9 {
            break;
        }
        let ns = s - (bx(s) - x) / d;
        if !(0.0..=1.0).contains(&ns) {
            break;
        }
        s = ns;
    }
    if (bx(s) - x).abs() > 1e-7 {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..60 {
            s = (lo + hi) / 2.0;
            if bx(s) < x { lo = s } else { hi = s }
        }
    }
    s
}
