//! Motion blur of keyframed moves: the shutter of the Transform effect.

use super::*;
use filmcraft_geom::Vec2;
use filmcraft_media::generators::GeneratorSource;
use filmcraft_media::{Generator, MediaSource};
use filmcraft_project::{ClipId, EffectInstance, Keyframe, Label, MediaClip, MediaRef, Param, SequenceSettings, TrackKind, find_effect};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, TimeRange};

const R: FrameRate = FrameRate::FPS_24;

struct Scene {
    p: Project,
    seq: ItemId,
    map: SourceMap,
}

fn scene(tracks: usize) -> Scene {
    let mut p = Project::new("blur");
    let seq = p.new_sequence("s", SequenceSettings { width: 320, height: 180, frame_rate: R, ..Default::default() }, tracks, 0, None);
    Scene { p, seq, map: SourceMap::default() }
}

impl Scene {
    /// A matte of one colour, `w` × `h`.
    fn matte(&mut self, color: [f32; 4], w: u32, h: u32) -> ItemId {
        let g = GeneratorSource::new(Generator::ColorMatte { color }, w, h, R, Tick(100 * TICKS_PER_SECOND));
        let clip = MediaClip {
            media: MediaRef::Generator(g.generator.clone()),
            info: g.info().clone(),
            interpret: Default::default(),
            mark_in: None,
            mark_out: None,
            markers: vec![],
            offline: false,
            proxy: None,
            proxy_made_from: None,
            identity: None,
            last_read: None,
        };
        let id = self.p.add_item("matte", Label::Iris, ItemKind::Media(Box::new(clip)), None);
        self.map.0.insert(id, Arc::new(g) as SharedSource);
        id
    }

    /// `item` on `track` for 48 frames from the start of the sequence.
    fn place(&mut self, track: usize, item: ItemId) -> ClipId {
        let ti = self.p.make_track_item(item, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, R.tick_of(48)), R).unwrap();
        let id = ti.id;
        let s = self.p.sequence_mut(self.seq).unwrap();
        s.video_tracks[track].items.push(ti);
        s.video_tracks[track].sort();
        id
    }

    fn clip(&mut self, c: ClipId) -> &mut TrackItem {
        self.p.sequence_mut(self.seq).unwrap().find_item_mut(c).unwrap().1
    }

    fn at(&self, frame: i64) -> Image {
        render_sequence(&self.p, self.seq, R.tick_of(frame), RenderOptions::default(), &self.map)
    }
}

/// Keyframes of a point that goes evenly through `(frame of the media, x)`.
fn slide(keys: &[(i64, f64)]) -> Param {
    let mut p = Param::new(ParamValue::Vec2(Vec2::new(keys[0].1, 90.0)));
    p.keyframes = keys.iter().map(|&(f, x)| Keyframe::new(R.tick_of(f), ParamValue::Vec2(Vec2::new(x, 90.0)))).collect();
    p
}

/// Transform that narrows the picture to a column and slides it, its own shutter open for 180°.
fn sliding_transform(keys: &[(i64, f64)]) -> EffectInstance {
    let mut e = find_effect("transform").unwrap().instance();
    e.params.insert("uniform_scale".into(), Param::new(ParamValue::Bool(false)));
    e.params.insert("scale_width".into(), Param::new(ParamValue::Float(5.0)));
    e.params.insert("shutter_override".into(), Param::new(ParamValue::Bool(true)));
    e.params.insert("position".into(), slide(keys));
    e
}

fn largest_difference(a: &Image, b: &Image) -> f32 {
    assert_eq!((a.w, a.h), (b.w, b.h));
    a.px.iter().zip(&b.px).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

/// The columns of the middle row that are partly covered.
fn partly_covered(img: &Image) -> usize {
    (0..img.w).filter(|&x| (0.02..0.98).contains(&img.get(x, img.h / 2)[3])).count()
}

/// The clip of a scene with one sliding Transform.
fn transform_scene(keys: &[(i64, f64)]) -> (Scene, ClipId) {
    let mut s = scene(1);
    let red = s.matte([1.0, 0.0, 0.0, 1.0], 320, 180);
    let c = s.place(0, red);
    s.clip(c).effects.insert(0, sliding_transform(keys));
    (s, c)
}

#[test]
fn a_transform_on_a_faster_clip_blurs_as_far_as_the_picture_moves() {
    // at 200 % the keyframes of 48 media frames pass in 24 frames of the sequence: the same picture as a clip at
    // 100 % whose keyframes are that close
    let (slow, _) = transform_scene(&[(0, 40.0), (24, 280.0)]);
    let (mut fast, c) = transform_scene(&[(0, 40.0), (48, 280.0)]);
    fast.clip(c).speed = 2.0;
    let (want, got) = (slow.at(12), fast.at(12));
    assert!(partly_covered(&want) >= 6, "10 px a frame at 180° smears both edges over 5 px: {}", partly_covered(&want));
    assert!(largest_difference(&want, &got) < 0.01, "{} columns partly covered, not {}", partly_covered(&got), partly_covered(&want));
}

#[test]
fn a_transform_held_still_by_a_frame_hold_is_sharp() {
    // Hold Filters stops the effects with the picture: nothing moves, so nothing blurs
    let (mut s, c) = transform_scene(&[(0, 40.0), (48, 280.0)]);
    let moving = partly_covered(&s.at(24));
    let it = s.clip(c);
    (it.frame_hold, it.hold_filters) = (Some(R.tick_of(24)), true);
    let held = partly_covered(&s.at(24));
    assert!(held <= 2 && moving > held, "{held} columns partly covered in the hold, {moving} while it moves");
    // without it the effects go on over the held picture
    s.clip(c).hold_filters = false;
    assert_eq!(partly_covered(&s.at(24)), moving);
}

#[test]
fn a_transform_on_a_reversed_clip_blurs_like_the_same_move_the_other_way() {
    let (there, _) = transform_scene(&[(0, 280.0), (48, 40.0)]);
    let (mut back, c) = transform_scene(&[(0, 40.0), (48, 280.0)]);
    back.clip(c).reverse = true;
    assert!(largest_difference(&there.at(20), &back.at(20)) < 0.01);
}
