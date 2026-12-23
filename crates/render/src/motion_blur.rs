//! Motion blur of a clip's own Motion: the shutter is open around the frame's time for a share of the frame, and the
//! picture is the mean of the places its keyframes take it to while it is.
//!
//! Every value comes from the clip (Motion ▸ Motion Blur and Shutter Angle), so a project draws the same on every
//! machine. Times are taken on the timeline and turned into the clip's effect time one by one, so speed, reverse and
//! frame holds count: a hold with Hold Filters stops the move, and the picture is sharp. A held keyframe is no move
//! either: the shutter stays on the side of the jump the frame's own time is on. Transform's shutter is its own
//! ([`crate::vfx::distort`]); a clip with both blurs in Transform first and in Motion after it.
//!
//! An effect that cuts the picture by another track, such as Track Matte Key, cuts it where that track shows in the
//! frame, which does not move with the clip. Such cuts are made after the shutter ([`Shutter::cuts`]).

use filmcraft_geom::{Affine, Rect, Vec2};
use filmcraft_project::effect::{SHUTTER_ANGLE, SHUTTER_CLOSED};
use filmcraft_project::{EffectInstance, MaskMode, Project, Sequence, TrackItem};
use filmcraft_time::Tick;

use crate::image::Image;
use crate::vfx::chv;
use crate::vfx::distort::{OneSide, Placed, blurred, shutter_samples, shutter_times};

/// A move of fewer output pixels than this, over a whole shutter at the speed of its fastest part, draws no blur anyone
/// could see: the picture is placed as without a shutter, which the graphics card can do.
const VISIBLE: f64 = 0.5;

/// Whether `item`'s Motion draws a shutter anywhere in the clip: it is switched on, open and over keyframes that move.
pub(crate) fn blurs(item: &TrackItem) -> bool {
    item.effect("motion").is_some_and(EffectInstance::motion_blurs)
}

/// Whether `e` only multiplies the picture by what another track shows at the same place of the frame.
fn cuts_by_a_track(e: &EffectInstance) -> bool {
    const STRETCH: u32 = 2;
    match e.effect.as_str() {
        "track_matte" => chv(e, "matte") > 0,
        "gradient_wipe_legacy" => chv(e, "layer") > 0 && chv(e, "placement") == STRETCH,
        _ => false,
    }
}

/// The effects of `item` that cut its picture by another track and can do so after the shutter: the last ones that
/// are switched on. `None` where a cut has to come before it, because another effect follows or because its mask moves
/// with the clip.
fn cuts_after_the_shutter(item: &TrackItem) -> Option<Vec<&EffectInstance>> {
    let masked = |e: &EffectInstance| e.masks.iter().any(|m| m.mode != MaskMode::None);
    let mut effects: Vec<&EffectInstance> = crate::standard_effects(item).filter(|e| e.enabled).collect();
    let last = effects.iter().rev().take_while(|e| cuts_by_a_track(e) && !masked(e)).count();
    let cuts = effects.split_off(effects.len() - last);
    (!effects.into_iter().any(cuts_by_a_track)).then_some(cuts)
}

/// The shutter of one clip's Motion at one time of the timeline, while its picture moves.
pub(crate) struct Shutter<'a> {
    seq: &'a Sequence,
    item: &'a TrackItem,
    t: Tick,
    /// The clip's picture in full-resolution pixels, and their aspect ratio ([`crate::motion_matrix`]).
    src: (u32, u32),
    par: Option<(u32, u32)>,
    /// Whether Auto Reframe's cover is part of the placement ([`crate::reframe_cover`]).
    cover: bool,
    /// Ticks of the timeline the shutter is open for, and from the frame's time to the middle of them: 0 unless a jump
    /// cuts one side of the shutter off.
    open: f64,
    middle: f64,
    /// The media times on the frame's side of every jump.
    side: (Tick, Tick),
    /// Output pixels per sequence pixel.
    scale: f64,
    samples: usize,
    /// Output pixels the picture goes while the shutter is open, at the speed of its fastest part.
    travel: f64,
    cuts: Vec<&'a EffectInstance>,
}

impl<'a> Shutter<'a> {
    /// `None` where the picture is drawn as without a shutter: it is off or closed, or what moves while it is open is too
    /// little to see, or an effect cuts the picture by another track and cannot do so after the shutter: the shutter
    /// would smear the edges of a cut that stays where it is.
    pub fn new(project: &Project, seq: &'a Sequence, item: &'a TrackItem, t: Tick, opts: crate::RenderOptions) -> Option<Self> {
        if !blurs(item) {
            return None;
        }
        let angle = item.effect("motion")?.f64_at(SHUTTER_ANGLE, item.effect_time_at(t)).min(360.0);
        // an adjustment layer without a size of its own is the size of the sequence
        let adjustment = crate::is_adjustment(project, item);
        let src = match crate::source_size(project, item.item) {
            Some(size) => size,
            None if adjustment => (seq.settings.width, seq.settings.height),
            None => return None,
        };
        // an adjustment layer's effects are drawn in the frame, not in a picture that Motion moves
        let cuts = if opts.effects && !adjustment { cuts_after_the_shutter(item)? } else { Vec::new() };
        let speed = item.effect_speed();
        if angle.is_nan() || angle <= SHUTTER_CLOSED || speed == 0.0 {
            return None;
        }
        let now = item.effect_time_at(t);
        let half = angle / 720.0 * seq.settings.frame_rate.frame_duration().0 as f64;
        // in ticks
        let OneSide { open, middle, side } = OneSide::of(half, 1.0, now, speed, item.effect("motion")?.jumps());
        if open < 1.0 {
            return None;
        }
        let mut shutter = Self {
            seq,
            item,
            t,
            src,
            par: crate::source_par(project, item.item),
            cover: opts.effects && !adjustment,
            open,
            middle,
            side,
            scale: opts.scale as f64,
            samples: 1,
            travel: 0.0,
            cuts,
        };
        let size = (src.0 as f64, src.1 as f64);
        (shutter.samples, shutter.travel) = shutter_samples(size, shutter.keys(), |k| shutter.placed(k));
        (shutter.travel >= VISIBLE).then_some(shutter)
    }

    pub fn samples(&self) -> usize {
        self.samples
    }

    /// The effects to leave out of the clip's picture and to draw, in this order, on the canvas [`Self::place`] gives.
    pub fn cuts(&self) -> &[&'a EffectInstance] {
        &self.cuts
    }

    /// The times of Motion's keyframes as shares of the shutter's time.
    fn keys(&self) -> impl Iterator<Item = f64> {
        let now = self.item.effect_time_at(self.t);
        let speed = self.item.effect_speed();
        let motion = self.item.effect("motion");
        motion
            .into_iter()
            .flat_map(|m| m.params.values())
            .flat_map(|p| p.lanes())
            .flat_map(|p| &p.keyframes)
            .map(move |k| ((k.time - now).0 as f64 / speed - self.middle) / self.open)
    }

    /// Where the clip's picture is at `k` of the shutter's time: its full-resolution pixels to output pixels.
    fn placed(&self, k: f64) -> Placed {
        let mt = self.item.effect_time_at(self.t + Tick((self.middle + k * self.open).round() as i64)).clamp(self.side.0, self.side.1);
        let motion = crate::motion_matrix(self.seq, self.item, self.src, self.par, mt);
        let m = if self.cover { crate::reframe_cover(self.seq, self.item, self.src, motion) } else { motion };
        let (rotation, anchor) = self.item.effect("motion").map_or((0.0, Vec2::ZERO), |e| (e.f64_at("rotation", mt), e.vec2_at("anchor", mt)));
        let anchor = if anchor.x.is_nan() { Vec2::new(self.src.0 as f64 / 2.0, self.src.1 as f64 / 2.0) } else { anchor };
        Placed { m: Affine::scale(self.scale, self.scale).then_apply(&m), opacity: 1.0, rotation, anchor }
    }

    /// The time of the shutter at which the picture is largest, and how many output pixels one of its pixels covers then.
    fn largest(&self) -> (f64, f64) {
        let size = |k: f64| stretch(&self.placed(k).m);
        shutter_times(self.keys()).into_iter().map(|k| (k, size(k))).fold((0.0, size(0.0)), |a, b| if b.1 > a.1 { b } else { a })
    }

    /// The most output pixels one pixel of the clip's picture covers while the shutter is open: the size to decode it at.
    pub fn stretch(&self) -> f64 {
        self.largest().1
    }

    /// `layer`, the clip's picture at any size, blurred on a canvas of `w` × `h`.
    pub fn place(&self, layer: &Image, w: usize, h: usize) -> Image {
        let to_source = Affine::scale(self.src.0 as f64 / layer.w.max(1) as f64, self.src.0 as f64 / layer.w.max(1) as f64);
        self.blurred(layer, w, h, |k| self.placed(k).m.then_apply(&to_source))
    }

    /// A graphic, which `draw` draws, blurred on a canvas of `w` × `h` ([`Self::drawn`]).
    pub fn place_drawn(&self, w: usize, h: usize, draw: impl FnOnce(&Affine, usize, usize) -> Option<(Image, i32, i32)>) -> Image {
        match self.drawn(w, h, draw) {
            Some((drawn, to_source)) => self.blurred(&drawn, w, h, |k| self.placed(k).m.then_apply(&to_source)),
            None => Image::new(w, h),
        }
    }

    /// The one picture of a graphic that every sample reads, and the matrix from its pixels to the graphic's. `draw`
    /// draws through a matrix from the graphic's pixels to those of a canvas of a size, and gives only the part of the
    /// canvas it covers, with its place there.
    ///
    /// It is drawn once, as large as it gets while the shutter is open, with all of it that crosses the canvas: also
    /// what lies outside the graphic's own frame, which shows without a shutter too. A part over a whole canvas away
    /// from the frame is left out, so a very fast move does not need a very large picture.
    pub(crate) fn drawn(&self, w: usize, h: usize, draw: impl FnOnce(&Affine, usize, usize) -> Option<(Image, i32, i32)>) -> Option<(Image, Affine)> {
        let base = self.placed(self.largest().0).m;
        let back = base.inverse()?;
        // the drawing to its place at a time of the shutter
        let moved = |k: f64| self.placed(k).m.then_apply(&back);
        let canvas = Rect::new(0.0, 0.0, w as f64, h as f64);
        let around = Rect::new(-canvas.w, -canvas.h, canvas.w * 3.0, canvas.h * 3.0);
        let back_to_drawing: Vec<Affine> = shutter_times(self.keys()).into_iter().filter_map(|k| moved(k).inverse()).collect();
        let seen = back_to_drawing.iter().map(|m| m.bounds(&canvas)).fold(canvas, |a, b| a.union(&b)).intersect(&around)?;
        // whole pixels, and one more around for the sampling
        let (x, y) = (seen.x.floor() - 1.0, seen.y.floor() - 1.0);
        let (across, down) = ((seen.right().ceil() + 1.0 - x) as usize, (seen.bottom().ceil() + 1.0 - y) as usize);
        let (part, left, top) = draw(&Affine::translate(-x, -y).then_apply(&base), across, down)?;
        // where the graphic is smaller the picture is halved, again and again, and needs a few pixels left for that
        const WIDEST: f64 = 64.0;
        let smaller = back_to_drawing.iter().map(stretch).fold(1.0, f64::max);
        let border = (2.0 * smaller).ceil().min(WIDEST) as usize;
        let place = Affine::translate(x + f64::from(left) - border as f64, y + f64::from(top) - border as f64);
        Some((bordered(&part, border), back.then_apply(&place)))
    }

    /// The mean of `src` over the shutter on a canvas of `w` × `h`, `placed` being its place there at a time.
    fn blurred(&self, src: &Image, w: usize, h: usize, placed: impl Fn(f64) -> Affine + Sync) -> Image {
        // Capped samples are spread over the gap between them, which reads the canvas that far around a pixel: a
        // border as wide keeps the smear even up to the frame's edge.
        const WIDEST: f64 = 256.0;
        let gap = self.travel / (self.samples - 1) as f64;
        let wanted = if gap > 1.0 && self.samples >= crate::transitions::MAX_BLUR_SAMPLES { (gap / 2.0).ceil().min(WIDEST) as usize + 1 } else { 0 };
        // A bordered canvas over the largest picture would come back empty: the clip is drawn without the border then.
        let border = if bordered_fits(w, h, wanted) { wanted } else { 0 };
        let out = Affine::translate(border as f64, border as f64);
        let sum = blurred(src, (w + 2 * border, h + 2 * border), self.samples, |k| (out.then_apply(&placed(k)), 1.0));
        if border == 0 { sum } else { cut(&sum, border, w, h) }
    }
}

/// Whether a `w` × `h` canvas inside a border is a picture that can be made.
pub(crate) fn bordered_fits(w: usize, h: usize, border: usize) -> bool {
    let side = |v: usize| v.saturating_add(border.saturating_mul(2));
    side(w).checked_mul(side(h)).is_some_and(|px| px <= Image::MAX_PIXELS)
}

/// The most output pixels one source pixel covers under `m`.
pub(crate) fn stretch(m: &Affine) -> f64 {
    m.a.hypot(m.b).max(m.c.hypot(m.d))
}

/// `img` inside a clear border.
fn bordered(img: &Image, border: usize) -> Image {
    let mut out = Image::new(img.w + 2 * border, img.h + 2 * border);
    if out.w == 0 || img.w == 0 {
        return out;
    }
    for (y, row) in img.px.chunks(img.w * 4).enumerate() {
        let to = ((y + border) * out.w + border) * 4;
        out.px[to..to + row.len()].copy_from_slice(row);
    }
    out
}

/// The `w` × `h` pixels of `img` inside a border.
fn cut(img: &Image, border: usize, w: usize, h: usize) -> Image {
    let mut out = Image::new(w, h);
    if out.w == 0 || img.w < w + border || img.h < h + border {
        return out;
    }
    for (y, row) in out.px.chunks_mut(w * 4).enumerate() {
        let from = ((y + border) * img.w + border) * 4;
        row.copy_from_slice(&img.px[from..from + w * 4]);
    }
    out
}
