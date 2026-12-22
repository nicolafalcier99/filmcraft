//! Which keyframe of a clip stands on a frame of the sequence.
//!
//! The playhead stands on frames; a keyframe can stand between two (an audio keyframe placed to the sample, a clip
//! whose start or speed is not on frames). It belongs to the frame nearest to it in the sequence, the later one when it
//! is exactly half-way, and inside the clip's ends to a frame of the clip: so each keyframe belongs to one frame.
use filmcraft_time::{FrameRate, Tick};

use crate::{Param, TrackItem};

/// The playhead's frame on a clip, and the keyframes around it.
#[derive(Clone, Copy, Debug)]
pub struct KeyClock<'a> {
    it: &'a TrackItem,
    rate: FrameRate,
    playhead: Tick,
}

fn nearest_frame(t: Tick, rate: FrameRate) -> i64 {
    let frame = rate.frame_at(t);
    let (from, to) = (rate.tick_of(frame), rate.tick_of(frame.saturating_add(1)));
    if (t - from).0 >= (to - t).0 { frame.saturating_add(1) } else { frame }
}

impl TrackItem {
    /// Timeline time at which the clip shows media time `m` (where a keyframe sits in the sequence).
    pub fn timeline_time_of(&self, m: Tick) -> Tick {
        let offset = if self.reverse { self.source_out() - m - Tick(1) } else { m - self.source_in };
        self.start + Tick((offset.0 as f64 / self.speed.abs().max(1e-6)).round() as i64)
    }

    pub fn key_clock(&self, playhead: Tick, rate: FrameRate) -> KeyClock<'_> {
        KeyClock { it: self, rate, playhead }
    }
}

impl KeyClock<'_> {
    /// The media time at the playhead, held inside the clip: where a new keyframe goes.
    pub fn media(&self) -> Tick {
        self.it.effect_time_at(self.it.held_time(self.playhead, self.rate))
    }

    /// The first and the last frame of the sequence that stand on the clip.
    fn frames(&self) -> (i64, i64) {
        let (start, last) = (self.it.start, self.rate.frame_at(self.it.end() - Tick(1)));
        let first = self.rate.frame_at(start);
        let first = if self.rate.tick_of(first) < start { first.saturating_add(1) } else { first };
        // a clip shorter than a frame can have none
        (first.min(last), last)
    }

    /// The frame of the sequence the keyframe at media time `k` belongs to.
    pub fn frame_of(&self, k: Tick) -> i64 {
        let time = self.it.timeline_time_of(k);
        let frame = nearest_frame(time, self.rate);
        if time < self.it.start || time >= self.it.end() {
            return frame;
        }
        let (first, last) = self.frames();
        frame.clamp(first, last)
    }

    /// The media time of the keyframe of `param` on the playhead's frame, the nearest to the playhead of several.
    pub fn here(&self, param: &Param) -> Option<Tick> {
        let media = self.media();
        // while the effects are held only the keyframe at that very time counts
        let held = self.it.effect_speed() == 0.0;
        let (first, last) = self.frames();
        let now = nearest_frame(self.playhead, self.rate).clamp(first, last);
        let keys = param.lanes().iter().flat_map(|lane| &lane.keyframes).map(|k| k.time);
        keys.filter(|&k| if held { k == media } else { k == media || self.frame_of(k) == now }).min_by_key(|k| k.0.abs_diff(media.0))
    }

    /// Where a value of `param` set at the playhead goes: to the keyframe there, or to a new one at the playhead.
    pub fn time_in(&self, param: &Param) -> Tick {
        self.here(param).unwrap_or_else(|| self.media())
    }

    /// The frame of the last keyframe before the playhead's frame, in the order the clip plays them.
    pub fn previous(&self, param: &Param) -> Option<Tick> {
        let now = nearest_frame(self.playhead, self.rate);
        param.key_times().into_iter().map(|k| self.frame_of(k)).filter(|&f| f < now).max().map(|f| self.rate.tick_of(f))
    }

    /// The frame of the first keyframe after the playhead's frame, in the order the clip plays them.
    pub fn next(&self, param: &Param) -> Option<Tick> {
        let now = nearest_frame(self.playhead, self.rate);
        param.key_times().into_iter().map(|k| self.frame_of(k)).filter(|&f| f > now).min().map(|f| self.rate.tick_of(f))
    }
}
